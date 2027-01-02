//! Demo mode: fictional bank and order accounts with invented bookings
//! (`--demo-seed` / `GIROCRAB_DEMO_SEED=1`). Deterministic and relative to
//! today so screenshots are reproducible. Nothing in here is real data.

use jiff::civil::Date;
use rusqlite::{Connection, params};

use crate::connectors::{descriptor, group_for};
use crate::error::CoreResult;
use crate::models::{AccountKind, ConnectorKind};
use crate::vault::Vault;

mod depots;
mod distributions;

/// Documents across three accounts, with origin and booking link varied independently.
fn demo_documents(conn: &Connection, today: Date) -> CoreResult<()> {
    // account, title, document type, days ago, bank document, linked counterparty
    let docs = [
        (
            "demo-giro",
            "REWE – Kassenbeleg",
            "beleg",
            2,
            false,
            Some("REWE Markt GmbH"),
        ),
        (
            "demo-giro",
            "Elektro Weber – Handwerkerrechnung",
            "beleg",
            1,
            false,
            None,
        ),
        (
            "demo-giro",
            "Musterbank – Kontoauszug",
            "kontoauszug",
            5,
            true,
            None,
        ),
        (
            "demo-giro",
            "Musterbank – Lastschriftbestätigung Strom",
            "postbox",
            20,
            true,
            Some("EnBW Energie Baden-Württemberg AG"),
        ),
        (
            "demo-visa",
            "IKEA – Rechnung Regal",
            "beleg",
            29,
            false,
            Some("IKEA Deutschland GmbH"),
        ),
        (
            "demo-visa",
            "Hotel Seeblick – Hotelrechnung",
            "beleg",
            3,
            false,
            None,
        ),
        (
            "demo-visa",
            "Visa Gold – Kreditkartenabrechnung",
            "kontoauszug",
            4,
            true,
            None,
        ),
        (
            "demo-depot",
            "MSCI World – Wertpapierabrechnung",
            "abrechnung",
            3,
            true,
            None,
        ),
        (
            "demo-depot",
            "Musterbank – Depotübersicht",
            "postbox",
            6,
            true,
            None,
        ),
        // Older ones (last year or before, whatever today is): the type and year filters of the
        // document list need more than one of each to show.
        (
            "demo-depot",
            "Musterbank – Jahressteuerbescheinigung",
            "steuer",
            400,
            true,
            None,
        ),
        (
            "demo-depot",
            "MSCI World – Wertpapierabrechnung Sparplan",
            "abrechnung",
            430,
            true,
            None,
        ),
        (
            "demo-giro",
            "Musterbank – Kontoauszug Jahresende",
            "kontoauszug",
            410,
            true,
            None,
        ),
    ];
    for (i, (account_ref, title, doc_type, days_ago, bank, counterparty)) in
        docs.into_iter().enumerate()
    {
        let (account_id, account_name): (i64, String) = conn.query_row(
            "SELECT id, name FROM accounts WHERE external_ref = ?1",
            [account_ref],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let mut date = crate::dates::iso(today - crate::dates::days(days_ago));
        let mut lines = vec![
            title.replace('–', "-"),
            "GiroCrab Demo - frei erfundene Beispieldaten".into(),
            format!("Konto: {account_name}"),
        ];
        let booking_id = if let Some(cp) = counterparty {
            let (id, booking_date, amount): (i64, String, i64) = conn.query_row(
                &format!(
                    "SELECT t.id, t.booking_date, t.amount_cents FROM transactions t
                     WHERE t.account_id = ?1 AND t.counterparty = ?2
                       AND NOT ({})
                     ORDER BY t.booking_date DESC, t.id DESC LIMIT 1",
                    crate::vault::PENDING_SQL
                ),
                params![account_id, cp],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            date = booking_date;
            lines.push(format!(
                "Betrag: {}",
                crate::money::format_cents(amount, "EUR".into())
            ));
            Some(id)
        } else {
            None
        };
        lines.push(format!("Datum: {date}"));
        lines.push(
            if bank {
                "Bankdokument aus der Postbox"
            } else {
                "Selbst hinzugefuegter Beleg"
            }
            .into(),
        );
        lines.push(
            if booking_id.is_some() {
                "Mit einer Buchung verknuepft"
            } else {
                "Ohne Buchungsverknuepfung"
            }
            .into(),
        );
        let source = if bank {
            format!("demo-bank:{account_ref}:{i}")
        } else {
            String::new()
        };
        crate::documents::insert_doc(
            conn,
            booking_id,
            Some(account_id),
            title,
            doc_type,
            "application/pdf",
            &format!("demo_dokument_{i}.pdf"),
            &crate::documents::simple_pdf(&lines),
            &source,
            &date,
        )?;
    }
    Ok(())
}

/// Order evidence mirrors the existing Amazon card payments. Only the card
/// settlement enters totals; the separate order account starts excluded.
fn demo_orders(conn: &Connection, card: i64, today: Date) -> CoreResult<u32> {
    conn.execute("INSERT INTO bank_connections(connector,display_name,login_name,sf_symbol,sync_key,sync_origins) VALUES ('amazon-orders','Amazon','demo-amazon-orders','shippingbox',?1,json_array(lower(hex(randomblob(16)))))", [crate::sync_merge::key_of_connection("amazon-orders", "demo-amazon-orders", "")])?;
    let cid = conn.last_insert_rowid();
    let (name, symbol, order) = group_for(AccountKind::Order);
    let group = Vault::ensure_group(conn, name, symbol, order)?;
    conn.execute("INSERT INTO accounts(connection_id,group_id,external_ref,name,bank_name,currency,kind,sf_symbol,include_in_total,total_ms,balance_derived,balance_date)
        VALUES (?1,?2,?3,'Amazon Bestellungen (Demo)','Amazon','EUR','order','shippingbox',0,0,1,?4)",
        params![cid,group,format!("amazon-orders-{cid}"),crate::dates::iso(today)])?;
    let account = conn.last_insert_rowid();
    let (uuid, _) = crate::user_groups::find_or_create(conn, "Bestellungen", "shippingbox", None)?;
    crate::user_groups::assign(conn, account, Some(&uuid), false)?;
    for (days, code, cents, item) in [
        (3, "302-1234567-8901234", -3999, "USB-Kabel"),
        (18, "302-2345678-9012345", -2490, "Buch"),
        (37, "302-3456789-0123456", -6149, "Haushaltsartikel"),
    ] {
        let date = crate::dates::iso(today - crate::dates::days(days));
        conn.execute("INSERT INTO transactions(account_id,external_id,booking_date,value_date,amount_cents,currency,counterparty,purpose,booking_text)
            VALUES (?1,?2,?3,?3,?4,'EUR','Amazon',?5,'Amazon-Bestellung')",
            params![account,format!("amazon:{code}"),date,cents,format!("{item} – Bestellung {code}")])?;
    }
    let date = crate::dates::iso(today - crate::dates::days(2));
    for (id, key, text) in [
        (
            account,
            "amazon-refund:302-1234567-8901234:0:1000",
            "Amazon-Erstattung",
        ),
        (card, "demo-amazon-bank-credit", "GUTSCHRIFT"),
    ] {
        conn.execute("INSERT INTO transactions(account_id,external_id,booking_date,value_date,amount_cents,currency,counterparty,purpose,booking_text)
            VALUES (?1,?2,?3,?3,1000,'EUR','Amazon','Erstattung für Bestellung 302-1234567-8901234',?4)",params![id,key,date,text])?;
    }
    conn.execute(
        "UPDATE accounts SET balance_cents=-11638 WHERE id=?1",
        [account],
    )?;
    Ok(5)
}

/// Pending card / bank holds (`external_id` with `pending-`, as connectors store them, #2368).
/// Never split; dated today and yesterday so they sit at the top of the list.
fn demo_pending_bookings(
    conn: &Connection,
    acc_ids: &std::collections::HashMap<&'static str, i64>,
    today: Date,
) -> CoreResult<u32> {
    let entries = [
        (
            "demo-giro",
            "pending-demo-giro-1",
            0_i64,
            -34_85_i64,
            "EDEKA Center",
            "Kartenzahlung girocard",
            "KARTENZAHLUNG",
        ),
        (
            "demo-visa",
            "pending-demo-visa-1",
            1,
            -54_90,
            "Zalando SE",
            "Online-Einkauf 80412-9910",
            "KARTENZAHLUNG",
        ),
        (
            "demo-giro",
            "pending-demo-giro-2",
            1,
            -11_40,
            "Bäckerei Konditorei König",
            "Kartenzahlung girocard",
            "KARTENZAHLUNG",
        ),
    ];
    let mut ins = conn.prepare(
        "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                                  currency, counterparty, counterparty_iban, purpose, booking_text, checked)
         VALUES (?1, ?2, ?3, ?3, ?4, 'EUR', ?5, '', ?6, ?7, 0)",
    )?;
    for (acc, ext, ago, cents, cp, purpose, bt) in entries {
        let date = crate::dates::iso(today - crate::dates::days(ago));
        ins.execute(params![acc_ids[acc], ext, date, cents, cp, purpose, bt])?;
    }
    Ok(entries.len() as u32)
}

/// Booked expenses with split parts (#2368, #1662): no own category and no loan link;
/// deterministic part UUIDs derived from each booking's identity and part content.
fn demo_split_bookings(
    conn: &Connection,
    acc_ids: &std::collections::HashMap<&'static str, i64>,
    cats: &std::collections::HashMap<&'static str, i64>,
    today: Date,
) -> CoreResult<u32> {
    type Part = (&'static str, i64, &'static str);
    let entries: &[(&str, &str, i64, i64, &str, &str, &str, &[Part])] = &[
        (
            "demo-giro",
            "demo-split-1",
            3,
            -82_40,
            "Kaufland",
            "Kartenzahlung girocard",
            "KARTENZAHLUNG",
            &[
                ("Supermarkt", -58_90, "Lebensmittel"),
                ("Drogerie", -23_50, "Drogerieartikel"),
            ],
        ),
        (
            "demo-giro",
            "demo-split-2",
            4,
            -96_00,
            "Trattoria Bella Vista",
            "Kartenzahlung girocard",
            "KARTENZAHLUNG",
            &[
                ("Restaurants & Cafés", -48_00, "Eigener Anteil"),
                ("Umbuchungen", -48_00, "zahlt Anna zurück"),
            ],
        ),
        (
            "demo-visa",
            "demo-split-3",
            6,
            -74_50,
            "MediaMarkt",
            "Online-Bestellung 491028",
            "KARTENZAHLUNG",
            &[
                ("Elektronik", -54_60, "USB-C Hub"),
                ("Haushalt", -19_90, "Batterien & Leuchtmittel"),
            ],
        ),
    ];
    let mut ins = conn.prepare(
        "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                                  currency, counterparty, counterparty_iban, purpose, booking_text, checked)
         VALUES (?1, ?2, ?3, ?3, ?4, 'EUR', ?5, '', ?6, ?7, 0)",
    )?;
    for (acc, ext, ago, cents, cp, purpose, bt, parts) in entries {
        let inputs: Vec<crate::models::TransactionSplitInput> = parts
            .iter()
            .map(|(cat, amt, note)| crate::models::TransactionSplitInput {
                uuid: None,
                category_id: Some(cats[cat]),
                amount_cents: *amt,
                note: (*note).into(),
            })
            .collect();
        crate::planning::validate_splits(*cents, &inputs)?;
        let date = crate::dates::iso(today - crate::dates::days(*ago));
        ins.execute(params![acc_ids[acc], ext, date, cents, cp, purpose, bt])?;
        let id = conn.last_insert_rowid();
        crate::planning::store_splits(conn, id, &inputs)?;
        crate::planning::derive_split_uuids(conn, id)?;
    }
    Ok(entries.len() as u32)
}

/// The quantity of a position (in euros) on one day. Names the primary key of `depot_observations`
/// from the left without a gap: it runs for every position and day, and without `kind` and
/// `currency` each run read all rows of the account (1 s of the demo's start).
const SET_OBSERVED_QUANTITY: &str = "UPDATE depot_observations SET quantity = ?1
     WHERE account_id = ?2 AND kind = 'position' AND position = ?3 AND currency = 'EUR'
       AND source = ?5 AND value_date = ?4";

/// Two possible duplicates, one of each kind (`vault/duplicates.rs`), so Konten ›
/// „Mögliche Duplikate …“ finds something: a bank booking next to its imported
/// row, and one booking fetched twice under two bank ids.
fn demo_duplicates(conn: &Connection, giro: i64, today: Date) -> CoreResult<u32> {
    let entries = [
        (
            "demo-duplicate-import",
            9,
            -46_90,
            "Buchhandlung Lesezeichen",
            "Kartenzahlung girocard",
        ),
        (
            "mm-demo-duplicate-import",
            10,
            -46_90,
            "BUCHHANDLUNG LESEZEICHEN GMBH",
            "Einkauf Bücher",
        ),
        (
            "demo-duplicate-bank-1",
            16,
            -27_50,
            "Gartencenter Grünwald",
            "Kartenzahlung girocard 60318",
        ),
        (
            "demo-duplicate-bank-2",
            16,
            -27_50,
            "Gartencenter Grünwald",
            "Kartenzahlung girocard 60318",
        ),
    ];
    let mut ins = conn.prepare(
        "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents,
                                  currency, counterparty, counterparty_iban, purpose, booking_text, checked)
         VALUES (?1, ?2, ?3, ?3, ?4, 'EUR', ?5, '', ?6, 'KARTENZAHLUNG', 1)",
    )?;
    for (ext, ago, cents, cp, purpose) in entries {
        let date = crate::dates::iso(today - crate::dates::days(ago));
        ins.execute(params![giro, ext, date, cents, cp, purpose])?;
    }
    Ok(entries.len() as u32)
}

/// Login name that switches a bank connection to the simulated demo bank
/// (Apple App Review, guideline 2.1(a)): case-insensitive `demo`, PIN `12345`,
/// any 4- or 6-digit TAN. No network access and no FinTS product ID needed.
pub const MAGIC_DEMO_LOGIN: &str = "demo";
pub const MAGIC_DEMO_PIN: &str = "12345";

/// Tags across categories (#228), enough to try the tag sheet with: the car and
/// a trip share the rental car; two tags have no bookings (one with a long name).
/// Each: name, colour, counterparty patterns, purpose patterns (SQL `LIKE`).
type DemoTag = (
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

const DEMO_TAGS: [DemoTag; 12] = [
    (
        "Auto",
        "#E67E22",
        // the Autobank rates are Girokonto bookings linked to the Autokredit (#36);
        // ADAC: the rule "Mitgliedschaften" gives "Auto" (#580)
        &[
            "Shell Station",
            "Aral AG",
            "EnBW%",
            "Sixt%",
            "Autobank AG",
            "ADAC%",
        ],
        &[],
    ),
    ("Urlaub", "#2E86DE", &["Sixt%"], &["ICE Ticket%"]),
    (
        "Familie",
        "#27AE60",
        &["dm-drogerie markt", "Apotheke am Markt"],
        &[],
    ),
    (
        "Abos",
        "#8E44AD",
        &["Spotify%", "Netflix%", "Apple Distribution%"],
        &[],
    ),
    (
        "Wohnung",
        "#16A085",
        &["Hausverwaltung%", "Telekom%", "IKEA%"],
        &[],
    ),
    (
        "Lebensmittel",
        "#D4AC0D",
        &["REWE%", "Lidl%", "EDEKA%", "Alnatura%", "Bäckerei%"],
        &[],
    ),
    ("Pendeln", "#7F8C8D", &[], &["Deutschlandticket%"]),
    ("Online bestellt", "#C0392B", &["Amazon%"], &[]),
    (
        "Versicherungen",
        "#2E86DE",
        &["Allianz%", "Techniker%"],
        &[],
    ),
    ("Steuern", "#C0392B", &["Finanzamt%", "ARD ZDF%"], &[]),
    ("Umzug 2027", "#16A085", &[], &[]),
    (
        "Steuererklärung 2026 – Belege für das Finanzamt sammeln",
        "#8E44AD",
        &[],
        &[],
    ),
];

fn demo_tags(conn: &Connection) -> CoreResult<()> {
    let now = crate::dates::now_ms();
    for (i, (name, color, counterparties, purposes)) in DEMO_TAGS.iter().enumerate() {
        conn.execute(
            "INSERT INTO tags(uuid, name, color_hex, sort_order, updated_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                crate::sync_merge::tag_uuid_for_name(name),
                name,
                color,
                i as i64,
                now
            ],
        )?;
        let tag = conn.last_insert_rowid();
        for (column, patterns) in [("counterparty", counterparties), ("purpose", purposes)] {
            for pattern in patterns.iter() {
                conn.execute(
                    &format!(
                        "INSERT OR IGNORE INTO transaction_tags(transaction_id, tag_id)
                         SELECT id, ?1 FROM transactions WHERE {column} LIKE ?2"
                    ),
                    params![tag, pattern],
                )?;
            }
        }
    }
    // split demo bookings carry them on their parts (#2773)
    crate::tags::normalize_part_tags(conn, None)?;
    conn.execute(
        // stamp: new demo bookings, nothing is replaced
        "UPDATE transactions SET tags_ms = ?1
          WHERE id IN (SELECT transaction_id FROM transaction_tags)",
        [now],
    )?;
    // rules that add tags (#580): two demo rules carry one, one rule only tags
    let uuid = |name: &str| crate::sync_merge::tag_uuid_for_name(name);
    for (rule, tag) in [("Miete", "Wohnung"), ("Mitgliedschaften", "Auto")] {
        conn.execute(
            "UPDATE rules SET tag_uuids = json_array(?2) WHERE name = ?1",
            params![rule, uuid(tag)],
        )?;
    }
    conn.execute(
        "INSERT INTO rules(name, category_id, field, match_kind, pattern, priority, enabled, tag_uuids)
         VALUES ('Mietwagen', NULL, 'counterparty', 'keyword', 'Sixt', 500, 1, json_array(?1))",
        [uuid("Urlaub")],
    )?;
    Ok(())
}

pub fn is_magic_demo_login(login: &str) -> bool {
    login.trim().eq_ignore_ascii_case(MAGIC_DEMO_LOGIN)
}

pub struct DemoAccountSpec {
    pub connector: ConnectorKind,
    pub external_ref: &'static str,
    pub name: &'static str,
    pub kind: AccountKind,
    pub iban: &'static str,
    /// Account number (loans: referenced in the Giro's instalment bookings).
    pub account_number: &'static str,
    /// Today's balance in cents.
    pub opening_cents: i64,
    /// Overrides the institute name in the sidebar.
    pub bank_name: &'static str,
    /// Loan: original amount (drives the repayment progress bar).
    pub principal_cents: Option<i64>,
}

pub const DEMO_ACCOUNTS: &[DemoAccountSpec] = &[
    DemoAccountSpec {
        connector: ConnectorKind::VolksbankKasselGoettingen,
        external_ref: "demo-giro",
        name: "Musterbank Girokonto",
        kind: AccountKind::Checking,
        iban: "DE89370400440532013000",
        account_number: "0532013000",
        opening_cents: 4_280_50,
        bank_name: "Musterbank",
        principal_cents: None,
    },
    DemoAccountSpec {
        connector: ConnectorKind::VolksbankKasselGoettingen,
        external_ref: "demo-tagesgeld",
        name: "Tagesgeld Plus",
        kind: AccountKind::Savings,
        iban: "DE75512108001245126199",
        account_number: "1245126199",
        opening_cents: 15_000_00,
        bank_name: "Musterbank",
        principal_cents: None,
    },
    DemoAccountSpec {
        connector: ConnectorKind::TradeRepublic,
        external_ref: "demo-depot",
        name: "Welt-Depot ETF",
        kind: AccountKind::Brokerage,
        iban: "",
        account_number: "",
        opening_cents: 22_875_00,
        bank_name: "Musterbank",
        principal_cents: None,
    },
    DemoAccountSpec {
        connector: ConnectorKind::AmericanExpress,
        external_ref: "demo-visa",
        name: "Visa Gold Kreditkarte",
        kind: AccountKind::CreditCard,
        iban: "",
        account_number: "",
        opening_cents: -642_80,
        bank_name: "Musterbank",
        principal_cents: None,
    },
    DemoAccountSpec {
        connector: ConnectorKind::VolksbankKasselGoettingen,
        external_ref: "demo-darlehen",
        name: "Immobilien-Darlehen",
        kind: AccountKind::Loan,
        iban: "",
        account_number: "4009988",
        opening_cents: -182_500_00,
        bank_name: "Musterbank",
        principal_cents: Some(250_000_00),
    },
    DemoAccountSpec {
        connector: ConnectorKind::TradeRepublic,
        external_ref: "demo-krypto",
        name: "Krypto-Depot",
        kind: AccountKind::Brokerage,
        iban: "",
        account_number: "",
        opening_cents: 6_200_00,
        bank_name: "Musterbank",
        principal_cents: None,
    },
    // appended: the demo bookings address the accounts above by their index
    DemoAccountSpec {
        connector: ConnectorKind::TradeRepublic,
        external_ref: "demo-einzeltitel",
        name: "Einzeltitel-Depot",
        kind: AccountKind::Brokerage,
        iban: "",
        account_number: "7104455001",
        opening_cents: 16_350_00,
        bank_name: "Musterbank",
        principal_cents: None,
    },
    // PayPal wallet, Amazon orders, a second Giro and a second savings account (#556); appended for the same reason. They share the card
    // login: a login of their own would join "Alle abrufen" without a demo sync behind it.
    DemoAccountSpec {
        connector: ConnectorKind::AmericanExpress,
        external_ref: "demo-paypal",
        name: "PayPal",
        kind: AccountKind::PaymentService,
        iban: "",
        account_number: "",
        opening_cents: 187_45,
        bank_name: "PayPal",
        principal_cents: None,
    },
    DemoAccountSpec {
        connector: ConnectorKind::AmericanExpress,
        external_ref: "demo-amazon",
        name: "Amazon Bestellungen",
        kind: AccountKind::PaymentService,
        iban: "",
        account_number: "",
        opening_cents: -164_39,
        bank_name: "Amazon",
        principal_cents: None,
    },
    DemoAccountSpec {
        connector: ConnectorKind::VolksbankKasselGoettingen,
        external_ref: "demo-giro2",
        name: "Gemeinschaftskonto",
        kind: AccountKind::Checking,
        iban: "DE12500105170648489890",
        account_number: "0648489890",
        opening_cents: 1_820_30,
        bank_name: "Musterbank",
        principal_cents: None,
    },
    DemoAccountSpec {
        connector: ConnectorKind::VolksbankKasselGoettingen,
        external_ref: "demo-tagesgeld2",
        name: "Tagesgeld Familie",
        kind: AccountKind::Savings,
        iban: "DE27100777770209299700",
        account_number: "0209299700",
        opening_cents: 8_500_00,
        bank_name: "Musterbank",
        principal_cents: None,
    },
];

pub(crate) type Tree<'a> = &'a [(
    &'static str,
    &'static str,
    &'static str,
    &'a [(&'static str, &'static str)],
)];

pub(crate) const STARTER_TREE: Tree = &[
    (
        "Einnahmen",
        "arrow.down.circle.fill",
        "#2E9D6A",
        &[
            ("Gehalt", "briefcase.fill"),
            ("Zinsen & Dividenden", "percent"),
            ("Sonstige Einnahmen", "plus.circle"),
        ],
    ),
    (
        "Wohnen & Energie",
        "house.fill",
        "#B7782F",
        &[
            ("Miete", "building.2.fill"),
            ("Energie", "bolt.fill"),
            ("Internet & Telefon", "wifi"),
            ("Haushalt", "sofa.fill"),
        ],
    ),
    (
        "Lebensmittel",
        "cart.fill",
        "#B5474F",
        &[
            ("Supermarkt", "cart"),
            ("Bäcker & Metzger", "fork.knife.circle"),
            ("Lebensmittelrettung", "leaf.fill"),
            ("Restaurants & Cafés", "fork.knife"),
            ("Lieferdienste", "takeoutbag.and.cup.and.straw.fill"),
        ],
    ),
    (
        "Mobilität",
        "car.fill",
        "#3A6FB0",
        &[
            ("ÖPNV & Bahn", "tram.fill"),
            ("Tanken", "fuelpump.fill"),
            ("Fahrrad", "bicycle"),
            ("Reisen", "airplane"),
        ],
    ),
    (
        "Einkaufen",
        "bag.fill",
        "#7D5BA6",
        &[
            ("Online-Shopping", "shippingbox.fill"),
            ("Elektronik", "desktopcomputer"),
            ("Drogerie", "cross.vial.fill"),
        ],
    ),
    (
        "Freizeit",
        "sparkles",
        "#2F8F9D",
        &[
            ("Streaming & Musik", "play.tv.fill"),
            ("Sport & Fitness", "figure.run"),
            ("Spiele", "gamecontroller.fill"),
        ],
    ),
    (
        "Versicherungen",
        "shield.lefthalf.filled",
        "#4B5D73",
        &[
            ("Krankenversicherung", "cross.case.fill"),
            ("Haftpflicht & Hausrat", "shield.fill"),
            ("Mitgliedschaften", "person.badge.shield.checkmark.fill"),
        ],
    ),
    (
        "Gebühren & Bargeld",
        "eurosign.circle.fill",
        "#7A808A",
        &[
            ("Bankgebühren", "building.columns"),
            ("Bargeld", "banknote"),
        ],
    ),
    (
        "Kredite & Darlehen",
        "house.circle.fill",
        "#6B7280",
        &[("Darlehensraten", "house")],
    ),
    (
        "Sparen & Investieren",
        "chart.line.uptrend.xyaxis.circle.fill",
        "#1F7A5C",
        &[
            ("ETF-Sparpläne", "chart.line.uptrend.xyaxis"),
            ("Krypto", "bitcoinsign.circle"),
            ("Aktien", "chart.bar.fill"),
        ],
    ),
    (
        "Umbuchungen",
        "arrow.left.arrow.right.circle.fill",
        "#9AA0A6",
        &[
            ("Kreditkartenabrechnung", "creditcard.fill"),
            ("Tagesgeld", "banknote.fill"),
            ("Eigene Konten", "arrow.left.arrow.right"),
        ],
    ),
];

/// (parent, position, (name, symbol)) of the starter category of vaults seeded before #3735. A
/// refund belongs into the category of its purchase; as income it would leave spending too high.
pub(crate) const FORMER_REFUND_CATEGORY: (&str, usize, (&str, &str)) = (
    "Einnahmen",
    2,
    ("Erstattungen", "arrow.uturn.backward.circle"),
);

fn categories(conn: &Connection) -> CoreResult<std::collections::HashMap<&'static str, i64>> {
    let mut map = std::collections::HashMap::new();
    for (i, (name, sym, color, kids)) in STARTER_TREE.iter().enumerate() {
        let role = crate::models::CategoryRole::from_builtin_role(name)
            .map(crate::models::CategoryRole::as_str);
        conn.execute(
            "INSERT INTO categories(parent_id, name, sf_symbol, color_hex, sort_order, builtin_role, role) VALUES (NULL, ?1, ?2, ?3, ?4, ?1, ?5)",
            params![name, sym, color, i as i32, role],
        )?;
        let pid = conn.last_insert_rowid();
        map.insert(*name, pid);
        for (j, (kid, ksym)) in kids.iter().enumerate() {
            let krole = crate::models::CategoryRole::from_builtin_role(kid)
                .map(crate::models::CategoryRole::as_str);
            conn.execute(
                "INSERT INTO categories(parent_id, name, sf_symbol, color_hex, sort_order, builtin_role, role) VALUES (?1, ?2, ?3, ?4, ?5, ?2, ?6)",
                params![pid, kid, ksym, color, j as i32, krole],
            )?;
            map.insert(*kid, conn.last_insert_rowid());
        }
    }
    for (name, cents) in STARTER_BUDGETS {
        conn.execute(
            "UPDATE categories SET budget_cents = ?2 WHERE name = ?1",
            params![name, cents],
        )?;
    }
    Ok(map)
}

#[cfg(test)]
pub(crate) fn seed_starter_on(conn: &Connection) -> CoreResult<()> {
    let cats = categories(conn)?;
    rules(conn, &cats)
}

/// Puts the starter categories and rules back as they were before #3735.
#[cfg(test)]
pub(crate) fn add_former_refund_starter(conn: &Connection) -> CoreResult<()> {
    let (parent, order, (kid, symbol)) = FORMER_REFUND_CATEGORY;
    conn.execute(
        "UPDATE categories SET sort_order = sort_order + 1 WHERE sort_order >= ?2
            AND parent_id = (SELECT id FROM categories WHERE name = ?1)",
        params![parent, order as i64],
    )?;
    conn.execute(
        "INSERT INTO categories(parent_id, name, sf_symbol, color_hex, sort_order, builtin_role)
         SELECT id, ?2, ?3, color_hex, ?4, ?2 FROM categories WHERE name = ?1",
        params![parent, kid, symbol, order as i64],
    )?;
    let (name, category, field, kind, pattern, min, _) = FORMER_REFUND_RULE;
    conn.execute(
        "UPDATE rules SET priority = priority + 10 WHERE priority BETWEEN 30 AND ?1 - 1",
        [TRANSFER_RULE_PRIORITY as i64],
    )?;
    conn.execute(
        "INSERT INTO rules(name, category_id, field, match_kind, pattern, min_amount_cents, priority, enabled)
         SELECT ?1, id, ?3, ?4, ?5, ?6, 30, 1 FROM categories WHERE name = ?2",
        params![name, category, field, kind, pattern, min],
    )?;
    Ok(())
}

/// Monthly budgets the starter tree comes with.
const STARTER_BUDGETS: &[(&str, i64)] = &[("Supermarkt", 60000), ("Restaurants & Cafés", 15000)];

/// Whether the live categories and rules are exactly the untouched starter seed
/// (#1992): every live row is a starter row (`builtin_role` = name) without an
/// edit stamp and with the seeded values, and nothing else is live. Also accepts
/// vaults with the former keywords (#4589), with the former category and rule for refunds (#3735) and pre-#3247 vaults that still carry the untouched legacy "Saveback & Round up"
/// category and starter rule (enabled before step 75 or disabled by step 75 with
/// `updated_ms = 0`). Anything uncertain (custom rows, edits, legacy rows
/// without provenance) is `false`.
pub(crate) fn is_untouched_starter(conn: &Connection) -> CoreResult<bool> {
    // one key per row, fields joined by tabs; the last field is "untouched"
    let opt = |v: Option<i64>| v.map(|v| v.to_string()).unwrap_or_default();
    let want_cats = |with_refunds: bool, with_legacy_saveback: bool| {
        let mut want = Vec::new();
        for (i, (name, sym, color, kids)) in STARTER_TREE.iter().enumerate() {
            let mut kids = kids.to_vec();
            let (parent, order, former) = FORMER_REFUND_CATEGORY;
            if with_refunds && *name == parent {
                kids.insert(order, former);
            }
            let rows = std::iter::once((i, *name, "", *sym))
                .chain(kids.iter().enumerate().map(|(j, k)| (j, k.0, *name, k.1)));
            for (order, cat, parent, sym) in rows {
                let budget = opt(STARTER_BUDGETS.iter().find(|b| b.0 == cat).map(|b| b.1));
                want.push(format!(
                    "{cat}\t{parent}\t{sym}\t{color}\t{order}\t{budget}\t1"
                ));
            }
            if with_legacy_saveback && *name == "Sparen & Investieren" {
                let order = kids.len();
                want.push(format!(
                    "Saveback & Round up\tSparen & Investieren\tgift.fill\t{color}\t{order}\t\t1"
                ));
            }
        }
        want
    };
    let cats = "SELECT c.name || char(9) || IFNULL(p.name, '') || char(9) || c.sf_symbol
                || char(9) || c.color_hex || char(9) || c.sort_order
                || char(9) || IFNULL(c.budget_cents, '') || char(9)
                || (c.builtin_role IS c.name AND c.merged_into IS NULL AND c.name_ms = 0
                    AND c.parent_ms = 0 AND c.symbol_ms = 0 AND c.color_ms = 0
                    AND c.budget_ms = 0 AND c.order_ms = 0)
           FROM categories c LEFT JOIN categories p ON p.id = c.parent_id
          WHERE c.deleted_ms IS NULL";
    let current_cats = same_keys(conn, cats, want_cats(false, false))?;
    let former_cats = !current_cats && same_keys(conn, cats, want_cats(true, false))?;
    if !current_cats && !former_cats && !same_keys(conn, cats, want_cats(true, true))? {
        return Ok(false);
    }
    let key = |(name, cat, field, kind, pattern, min, max): &StarterRule, prio: usize, enabled| {
        let (min, max) = (opt(*min), opt(*max));
        format!("{name}\t{cat}\t{field}\t{kind}\t{pattern}\t{min}\t{max}\t{prio}\t{enabled}\t1")
    };
    let want_rules = |rules: &[StarterRule], first_disabled: bool| -> Vec<String> {
        rules
            .iter()
            .enumerate()
            .map(|(i, rule)| key(rule, (i + 1) * 10, u8::from(i > 0 || !first_disabled)))
            .collect()
    };
    let rules = "SELECT r.name || char(9) || IFNULL(c.name, '') || char(9) || r.field
                || char(9) || r.match_kind || char(9) || r.pattern
                || char(9) || IFNULL(r.min_amount_cents, '') || char(9) || IFNULL(r.max_amount_cents, '')
                || char(9) || r.priority || char(9) || r.enabled || char(9)
                || (r.case_sensitive = 0 AND r.account_id IS NULL
                    AND r.updated_ms = 0 AND r.tag_uuids = '' AND r.merged_into IS NULL
                    AND c.builtin_role IS c.name AND c.deleted_ms IS NULL)
           FROM rules r LEFT JOIN categories c ON c.id = r.category_id
          WHERE r.deleted_ms IS NULL";
    // Vaults seeded before #3510 have no rule for transfers; a deleted one is an edit.
    let had_transfer_rule: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM rules WHERE match_kind = 'counter_booking')",
        [],
        |r| r.get(0),
    )?;
    let untouched = |starter: &[StarterRule], first_disabled: bool| -> CoreResult<bool> {
        let former: Vec<_> = starter.iter().map(with_former_keywords).collect();
        for starter in [starter, &former] {
            let mut want = want_rules(starter, first_disabled);
            if had_transfer_rule {
                want.push(key(&TRANSFER_RULE, TRANSFER_RULE_PRIORITY, 1));
            }
            if same_keys(conn, rules, want)? {
                return Ok(true);
            }
        }
        Ok(false)
    };
    if current_cats {
        return untouched(starter_rules(), false);
    }
    let mut former = starter_rules().to_vec();
    former.insert(2, FORMER_REFUND_RULE);
    if former_cats {
        return untouched(&former, false);
    }
    // Pre-#3247 vaults carry the legacy "Saveback & Round up" category and starter rule
    // (enabled before step 75, disabled by step 75 with updated_ms = 0); keep treating
    // them as untouched so DB import still replaces the starter tree.
    let mut legacy = Vec::with_capacity(former.len() + 1);
    legacy.push((
        "Saveback & Round up",
        "Saveback & Round up",
        "any",
        "keyword",
        "Saveback|Round up",
        None,
        None,
    ));
    legacy.extend(former);
    Ok(untouched(&legacy, true)? || untouched(&legacy, false)?)
}

/// Whether `sql` yields exactly the keys in `want` (in any order).
fn same_keys(conn: &Connection, sql: &str, mut want: Vec<String>) -> CoreResult<bool> {
    let mut live: Vec<String> = conn
        .prepare(sql)?
        .query_map([], |r| {
            Ok(r.get::<_, Option<String>>(0)?.unwrap_or_default())
        })?
        .collect::<Result<_, _>>()?;
    live.sort();
    want.sort();
    Ok(live == want)
}

/// (name, category, field, kind, pattern, min, max) of a starter rule.
type StarterRule = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Option<i64>,
    Option<i64>,
);

/// The starter rule for transfers between own accounts (#3510). The words are those the core
/// reads as a transfer without a category (`merchants::text_signals`), but not "Bankeinzug": a
/// purchase can name how it was funded, and top-ups of a payment service need no wording.
const TRANSFER_RULE: StarterRule = (
    "Umbuchungen erkennen",
    "Umbuchungen",
    "any",
    "counter_booking",
    "Umbuchung|Übertrag|eigenes Konto|eigene Konten|Zahlung erhalten|Einzahlung|\
     Kreditkartenabrechnung|Visa-Kartenabrechnung|Monatsabrechnung Visa",
    None,
    None,
);

/// Far behind the others, so that new rules fit before it (`Vault::save_rule`).
const TRANSFER_RULE_PRIORITY: usize = 1_000_000;

/// Starter rule of vaults seeded before #3735, third in [`starter_rules`].
const FORMER_REFUND_RULE: StarterRule = (
    "Erstattungen",
    "Erstattungen",
    "any",
    "keyword",
    "Erstattung|Rückerstattung|Gutschrift Retoure",
    Some(1),
    None,
);

/// (name, keywords) of the starter rules of vaults seeded before #4589. They also matched inside
/// a word: "OBI" in "Tobias". The short words now only match as a word of their own.
const FORMER_KEYWORDS: &[(&str, &str)] = &[
    ("Aktien-Sparplan", "Bayer"),
    (
        "Supermärkte",
        "REWE|EDEKA|ALDI|LIDL|Alnatura|Kaufland|Penny|Netto",
    ),
    ("Lieferdienste", "Lieferando|Wolt"),
    ("Tanken & Laden", "Aral|Shell|Esso|EnBW|IONITY|Tesla"),
    ("Baumarkt & Möbel", "HORNBACH|OBI|BAUHAUS|IKEA|toom"),
    ("Reisen", "Hotel|Lufthansa|Booking.com|Airbnb|Sixt"),
];

/// `rule` as vaults seeded before #4589 have it.
fn with_former_keywords(rule: &StarterRule) -> StarterRule {
    let mut rule = *rule;
    if let Some((_, words)) = FORMER_KEYWORDS.iter().find(|f| f.0 == rule.0) {
        (rule.3, rule.4) = ("keyword", *words);
    }
    rule
}

/// The starter rules before [`TRANSFER_RULE`], in priority order.
fn starter_rules() -> &'static [StarterRule] {
    &[
        (
            "Gehalt",
            "Gehalt",
            "any",
            "keyword",
            "Gehalt|Lohn",
            Some(1),
            None,
        ),
        (
            "Zinsen & Dividenden",
            "Zinsen & Dividenden",
            "any",
            "regex",
            r"\b(Zinsen|Dividende|Ertrag)\b",
            Some(1),
            None,
        ),
        (
            "Tagesgeld",
            "Tagesgeld",
            "purpose",
            "keyword",
            "Tagesgeld",
            None,
            None,
        ),
        (
            "Kreditkarte",
            "Kreditkartenabrechnung",
            "any",
            "keyword",
            "Kreditkartenabrechnung|Zahlung erhalten",
            None,
            None,
        ),
        (
            "Eigene Konten",
            "Eigene Konten",
            "any",
            "keyword",
            "Einzahlung|Aufladung|Eigenes Konto|Bankeinzug",
            None,
            None,
        ),
        (
            "ETF-Sparpläne",
            "ETF-Sparpläne",
            "counterparty",
            "regex",
            r"(?i)(MSCI|STOXX|FTSE|AI & Big Data|S&P 500)",
            None,
            Some(0),
        ),
        (
            "Krypto",
            "Krypto",
            "counterparty",
            "keyword",
            "Bitcoin|Ethereum",
            None,
            Some(0),
        ),
        (
            "Aktien-Sparplan",
            "Aktien",
            "counterparty",
            "regex",
            r"\bBayer\b",
            None,
            Some(0),
        ),
        (
            "Darlehen",
            "Darlehensraten",
            "any",
            "keyword",
            "Darlehensrate|Tilgung",
            None,
            None,
        ),
        (
            "Supermärkte",
            "Supermarkt",
            "counterparty",
            "regex",
            r"REWE|EDEKA|\bALDI\b|LIDL|Alnatura|Kaufland|Penny|\bNetto",
            None,
            Some(0),
        ),
        (
            "Bäcker & Metzger",
            "Bäcker & Metzger",
            "counterparty",
            "keyword",
            "Vinzenz Murr|Metzgerei|Bäckerei",
            None,
            Some(0),
        ),
        (
            "Lebensmittelrettung",
            "Lebensmittelrettung",
            "counterparty",
            "keyword",
            "Too Good To Go",
            None,
            Some(0),
        ),
        (
            "Restaurants",
            "Restaurants & Cafés",
            "any",
            "keyword",
            "Restaurant|Café|Pizzeria|Trattoria",
            None,
            Some(0),
        ),
        (
            "Lieferdienste",
            "Lieferdienste",
            "any",
            "regex",
            r"Lieferando|\bWolt\b",
            None,
            Some(0),
        ),
        (
            "Energie",
            "Energie",
            "counterparty",
            "keyword",
            "EnBW Energie|Stadtwerke",
            None,
            Some(0),
        ),
        (
            "Telefon & Internet",
            "Internet & Telefon",
            "counterparty",
            "keyword",
            "Telekom|Vodafone|congstar",
            None,
            Some(0),
        ),
        (
            "Bahn & ÖPNV",
            "ÖPNV & Bahn",
            "any",
            "regex",
            r"(?i)^DB\s+(Fernverkehr|Vertrieb)|NVV|Deutschlandticket",
            None,
            Some(0),
        ),
        (
            "Tanken & Laden",
            "Tanken",
            "counterparty",
            "regex",
            r"\b(Aral|Shell|Esso)\b|EnBW|IONITY|Tesla",
            None,
            Some(0),
        ),
        (
            "Baumarkt & Möbel",
            "Haushalt",
            "counterparty",
            "regex",
            r"HORNBACH|\bOBI\b|BAUHAUS|IKEA|\btoom\b",
            None,
            Some(0),
        ),
        (
            "Fahrrad",
            "Fahrrad",
            "counterparty",
            "keyword",
            "Fixbike",
            None,
            Some(0),
        ),
        (
            "Reisen",
            "Reisen",
            "any",
            "regex",
            r"Hotel|Lufthansa|Booking\.com|Airbnb|\bSixt\b",
            None,
            Some(0),
        ),
        (
            "Online-Shops",
            "Online-Shopping",
            "any",
            "keyword",
            "Amazon|AMZN|Zalando|eBay",
            None,
            Some(0),
        ),
        (
            "Elektronik",
            "Elektronik",
            "counterparty",
            "keyword",
            "MediaMarkt|Cyberport|Apple Distribution",
            None,
            Some(0),
        ),
        (
            "Drogerie",
            "Drogerie",
            "counterparty",
            "keyword",
            "dm-drogerie|Rossmann|Apotheke",
            None,
            Some(0),
        ),
        (
            "Streaming",
            "Streaming & Musik",
            "any",
            "keyword",
            "Spotify|Netflix|APPLE.COM|Disney",
            None,
            Some(0),
        ),
        (
            "Fitness",
            "Sport & Fitness",
            "counterparty",
            "keyword",
            "FitX|Kletterhalle",
            None,
            Some(0),
        ),
        (
            "Spiele",
            "Spiele",
            "any",
            "keyword",
            "Steam|Nintendo",
            None,
            Some(0),
        ),
        (
            "Krankenversicherung",
            "Krankenversicherung",
            "purpose",
            "keyword",
            "Krankenversicherung",
            None,
            Some(0),
        ),
        (
            "Haftpflicht",
            "Haftpflicht & Hausrat",
            "purpose",
            "regex",
            r"(Haftpflicht|Hausrat)",
            None,
            Some(0),
        ),
        (
            "Miete",
            "Miete",
            "counterparty",
            "keyword",
            "Hausverwaltung",
            None,
            Some(0),
        ),
        (
            "Rundfunkbeitrag",
            "Haushalt",
            "counterparty",
            "keyword",
            "Beitragsservice",
            None,
            Some(0),
        ),
        (
            "Mitgliedschaften",
            "Mitgliedschaften",
            "counterparty",
            "keyword",
            "ADAC",
            None,
            Some(0),
        ),
        (
            "Kontoführung",
            "Bankgebühren",
            "any",
            "keyword",
            "Kontoführung|Entgelt",
            None,
            Some(0),
        ),
        (
            "Geldautomat",
            "Bargeld",
            "booking_text",
            "keyword",
            "Bargeldauszahlung|Geldautomat",
            None,
            None,
        ),
    ]
}

fn rules(conn: &Connection, cat: &std::collections::HashMap<&'static str, i64>) -> CoreResult<()> {
    let numbered = starter_rules().iter().zip(1..).map(|(r, i)| (r, i * 10));
    for ((name, c, field, kind, pattern, min, max), priority) in
        numbered.chain([(&TRANSFER_RULE, TRANSFER_RULE_PRIORITY)])
    {
        conn.execute(
            "INSERT INTO rules(name, category_id, field, match_kind, pattern, min_amount_cents, max_amount_cents, priority, enabled)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1)",
            params![name, cat[c], field, kind, pattern, min, max, priority as i64],
        )?;
    }
    Ok(())
}

/// (account index, days ago, cents, counterparty, purpose, booking text) – invented bookings
/// (the car-loan rates of the manual demo loan are followed by PayPal, Amazon orders and second Giro/savings bookings).
const BOOKINGS: &[(usize, i64, i64, &str, &str, &str)] = &[
    (
        0,
        52,
        365000,
        "TechNova GmbH",
        "Gehalt September",
        "LOHN/GEHALT",
    ),
    (
        0,
        22,
        365000,
        "TechNova GmbH",
        "Gehalt Oktober",
        "LOHN/GEHALT",
    ),
    (
        0,
        38,
        41230,
        "Finanzamt Musterstadt",
        "Einkommensteuer Erstattung",
        "GUTSCHRIFT",
    ),
    (
        0,
        55,
        -115000,
        "Hausverwaltung Nord GmbH",
        "Miete und Nebenkosten Oktober",
        "DAUERAUFTRAG",
    ),
    (
        0,
        25,
        -115000,
        "Hausverwaltung Nord GmbH",
        "Miete und Nebenkosten November",
        "DAUERAUFTRAG",
    ),
    (
        0,
        50,
        -9500,
        "EnBW Energie Baden-Württemberg AG",
        "Abschlag Strom",
        "FOLGELASTSCHRIFT",
    ),
    (
        0,
        20,
        -9500,
        "EnBW Energie Baden-Württemberg AG",
        "Abschlag Strom",
        "FOLGELASTSCHRIFT",
    ),
    (
        0,
        30,
        -4495,
        "Telekom Deutschland GmbH",
        "Festnetz und Internet",
        "FOLGELASTSCHRIFT",
    ),
    (
        0,
        45,
        -1836,
        "ARD ZDF Deutschlandradio Beitragsservice",
        "Rundfunkbeitrag Quartal",
        "FOLGELASTSCHRIFT",
    ),
    (
        0,
        56,
        -95000,
        "Darlehensrate Zins & Tilgung Kto 4009988",
        "Darlehensrate Zins & Tilgung Kto 4009988",
        "LASTSCHRIFT",
    ),
    (
        0,
        26,
        -95000,
        "Darlehensrate Zins & Tilgung Kto 4009988",
        "Darlehensrate Zins & Tilgung Kto 4009988",
        "LASTSCHRIFT",
    ),
    (
        0,
        54,
        -30000,
        "Tagesgeld Übertrag",
        "Tagesgeld Übertrag",
        "UMBUCHUNG",
    ),
    // the other side of the transfer above: only the counter booking tells (#3510)
    (
        1,
        54,
        30000,
        "Erika Mustermann",
        "Gutschrift vom Girokonto",
        "GUTSCHRIFT",
    ),
    (
        0,
        2,
        -4782,
        "REWE Markt GmbH",
        "Kartenzahlung girocard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        17,
        -6315,
        "REWE Markt GmbH",
        "Kartenzahlung girocard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        41,
        -3840,
        "REWE Markt GmbH",
        "Kartenzahlung girocard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        6,
        -2977,
        "Lidl Dienstleistung GmbH",
        "Kartenzahlung girocard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        33,
        -5108,
        "Lidl Dienstleistung GmbH",
        "Kartenzahlung girocard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        11,
        -7264,
        "EDEKA Center",
        "Kartenzahlung girocard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        9,
        -2345,
        "dm-drogerie markt",
        "Kartenzahlung girocard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        36,
        -3190,
        "dm-drogerie markt",
        "Kartenzahlung girocard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        15,
        -1429,
        "Rossmann",
        "Kartenzahlung girocard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        4,
        -680,
        "Bäckerei Konditorei König",
        "Kartenzahlung girocard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        28,
        -3456,
        "Alnatura Bio-Supermarkt",
        "Kartenzahlung girocard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        13,
        -1875,
        "Apotheke am Markt",
        "Kartenzahlung girocard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        51,
        -4900,
        "DB Vertrieb GmbH",
        "Deutschlandticket November",
        "FOLGELASTSCHRIFT",
    ),
    (
        0,
        21,
        -4900,
        "DB Vertrieb GmbH",
        "Deutschlandticket Dezember",
        "FOLGELASTSCHRIFT",
    ),
    (
        0,
        40,
        -7490,
        "DB Vertrieb GmbH",
        "ICE Ticket Kassel-Hamburg",
        "KARTENZAHLUNG",
    ),
    (
        0,
        8,
        -6843,
        "Shell Station",
        "Kartenzahlung girocard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        34,
        -7210,
        "Aral AG",
        "Kartenzahlung girocard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        19,
        -2136,
        "EnBW mobility+ Ladestrom",
        "Ladevorgang",
        "LASTSCHRIFT",
    ),
    (
        3,
        43,
        -18900,
        "Sixt GmbH & Co. Autovermietung",
        "Mietwagen Wochenende",
        "KARTENZAHLUNG",
    ),
    (
        3,
        3,
        -3999,
        "Amazon.de",
        "Bestellung 302-1234567-8901234",
        "KARTENZAHLUNG",
    ),
    (
        3,
        18,
        -2490,
        "Amazon.de",
        "Bestellung 302-2345678-9012345",
        "KARTENZAHLUNG",
    ),
    (
        3,
        37,
        -6149,
        "Amazon.de",
        "Bestellung 302-3456789-0123456",
        "KARTENZAHLUNG",
    ),
    (
        3,
        10,
        -299,
        "Apple Distribution International",
        "iCloud+ Speicher",
        "KARTENZAHLUNG",
    ),
    (
        3,
        42,
        -1299,
        "Apple Distribution International",
        "Apple Music",
        "KARTENZAHLUNG",
    ),
    (
        3,
        29,
        -12900,
        "IKEA Deutschland GmbH",
        "Kartenzahlung Regal",
        "KARTENZAHLUNG",
    ),
    (
        3,
        14,
        -1099,
        "Spotify AB",
        "Spotify Premium",
        "KARTENZAHLUNG",
    ),
    (
        3,
        16,
        -1399,
        "Netflix International B.V.",
        "Netflix Standard",
        "KARTENZAHLUNG",
    ),
    (
        0,
        48,
        -2780,
        "Allianz Versicherungs-AG",
        "Hausrat Beitrag",
        "FOLGELASTSCHRIFT",
    ),
    (
        0,
        31,
        6500,
        "Techniker Krankenkasse",
        "Bonusprogramm Erstattung",
        "GUTSCHRIFT",
    ),
    (
        0,
        46,
        -5400,
        "ADAC e.V.",
        "Mitgliedsbeitrag",
        "FOLGELASTSCHRIFT",
    ),
    (
        0,
        5,
        -3500,
        "Max Mustermann",
        "Danke für das Auslegen",
        "ÜBERWEISUNG",
    ),
    (0, 12, 2000, "Laura Schneider", "Kinokarten", "GUTSCHRIFT"),
    (
        0,
        27,
        -6000,
        "Lukas Weber",
        "Geburtstagsgeschenk Anteil",
        "ÜBERWEISUNG",
    ),
    (
        0,
        35,
        4250,
        "Hannah Berger",
        "Restaurant Anteil",
        "GUTSCHRIFT",
    ),
    (0, 1, -1500, "Tim Hoffmann", "Konzertticket", "ÜBERWEISUNG"),
    (
        0,
        7,
        -2500,
        "Abri Jiabowsky",
        "Anteil Abendessen",
        "ÜBERWEISUNG",
    ),
    (
        0,
        54,
        -28900,
        "Autobank AG",
        "Rate Kreditvertrag 7731045 Autokredit",
        "LASTSCHRIFT",
    ),
    (
        0,
        24,
        -28900,
        "Autobank AG",
        "Rate Kreditvertrag 7731045 Autokredit",
        "LASTSCHRIFT",
    ),
    (
        7,
        4,
        -2499,
        "Spotify AB",
        "PayPal-Zahlung Spotify Premium",
        "ZAHLUNG",
    ),
    (
        7,
        9,
        -5990,
        "Zalando SE",
        "PayPal-Zahlung Bestellung 10458-2291",
        "ZAHLUNG",
    ),
    (
        7,
        15,
        12000,
        "Anna Becker",
        "Rückzahlung Konzertkarten",
        "ZAHLUNG ERHALTEN",
    ),
    (
        7,
        27,
        -1899,
        "eBay Kleinanzeigen",
        "PayPal-Zahlung Kamerazubehör",
        "ZAHLUNG",
    ),
    (
        7,
        41,
        -3450,
        "Steam Games S.a.r.l.",
        "PayPal-Zahlung Spielekauf",
        "ZAHLUNG",
    ),
    (
        7,
        60,
        25000,
        "Giro Musterbank",
        "Aufladung vom Girokonto",
        "GUTHABEN",
    ),
    // … and of the top-up above
    (
        0,
        60,
        -25000,
        "PayPal Europe S.a.r.l. et Cie S.C.A",
        "Guthaben PayPal-Konto",
        "LASTSCHRIFT",
    ),
    (
        8,
        2,
        -4799,
        "Amazon",
        "Kopfhörer Bluetooth – Bestellung 303-4455667-1020304",
        "Amazon-Bestellung",
    ),
    (
        8,
        10,
        1599,
        "Amazon",
        "Erstattung für Bestellung 303-5566778-2131415",
        "Amazon-Erstattung",
    ),
    (
        8,
        14,
        -1599,
        "Amazon",
        "2× USB-C Ladekabel – Bestellung 303-5566778-2131415",
        "Amazon-Bestellung",
    ),
    (
        8,
        33,
        -8990,
        "Amazon",
        "Kaffeebohnen 1 kg; Entkalker – Bestellung 303-6677889-3242526",
        "Amazon-Bestellung",
    ),
    (
        8,
        45,
        -2650,
        "Amazon",
        "Buch: Rust in Action – Bestellung 303-7788990-4353637",
        "Amazon-Bestellung",
    ),
    (
        9,
        20,
        280000,
        "Erika Mustermann",
        "Gehalt Anteil Oktober",
        "DAUERAUFTRAG",
    ),
    (
        9,
        8,
        -45000,
        "Hausverwaltung Nord",
        "Nebenkosten Abschlag",
        "DAUERAUFTRAG",
    ),
    (
        9,
        3,
        -12740,
        "REWE Markt GmbH",
        "Wocheneinkauf",
        "KARTENZAHLUNG",
    ),
    (10, 30, 1250, "Musterbank", "Zinsgutschrift Q3", "ZINSEN"),
    (
        10,
        12,
        50000,
        "Gemeinschaftskonto",
        "Sparrate Urlaub",
        "UEBERTRAG",
    ),
];

struct Tx {
    account: &'static str,
    date: Date,
    cents: i64,
    counterparty: String,
    purpose: String,
    booking_text: String,
}

fn generate(today: Date) -> Vec<Tx> {
    BOOKINGS
        .iter()
        .map(|(acc, ago, cents, cp, purpose, bt)| Tx {
            account: DEMO_ACCOUNTS[*acc].external_ref,
            date: today - crate::dates::days(*ago),
            cents: *cents,
            counterparty: cp.to_string(),
            purpose: purpose.to_string(),
            booking_text: bt.to_string(),
        })
        .collect()
}

#[uniffi::export]
impl Vault {
    /// For a brand-new personal vault: the German category tree and the
    /// starter rules (no accounts, no bookings). Returns the number of
    /// categories created; no-op if categories exist or ever existed (deleted
    /// starter categories must not come back and spread to other devices).
    pub fn seed_starter_categories(&self) -> Result<u32, crate::error::CoreError> {
        let db = self.db()?;
        // includes soft-deleted rows
        let n: i64 = db.query_row("SELECT count(*) FROM categories", [], |r| r.get(0))?;
        if n > 0 {
            return Ok(0);
        }
        let tx = db.unchecked_transaction()?;
        let cats = categories(&tx)?;
        rules(&tx, &cats)?;
        crate::sync_merge::fill_missing_uuids(&tx)?;
        tx.commit()?;
        Ok(cats.len() as u32)
    }

    /// Number of accounts (0 = nothing synced yet).
    pub fn account_count(&self) -> Result<u32, crate::error::CoreError> {
        let db = self.db()?;
        Ok(db.query_row(
            "SELECT count(*) FROM accounts WHERE deleted_ms IS NULL",
            [],
            |r| r.get::<_, i64>(0),
        )? as u32)
    }

    /// Whether the vault ever held an account. Counts every row, so a vault
    /// whose accounts are all deleted still syncs once deletions keep rows.
    pub fn has_account_history(&self) -> Result<bool, crate::error::CoreError> {
        let db = self.db()?;
        Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM accounts)", [], |r| r.get(0))?)
    }

    /// Fills an empty vault with fictitious demo data for all 7 banks
    /// (accounts incl. loans, ~6 months of bookings, categories, rules).
    /// Returns the number of bookings created. No-op if data exists.
    pub fn seed_demo_data(&self) -> Result<u32, crate::error::CoreError> {
        if !self.is_empty()? {
            return Ok(0);
        }
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        let cats = categories(&tx)?;
        rules(&tx, &cats)?;
        crate::sync_merge::fill_missing_uuids(&tx)?;
        let mut conn_ids = std::collections::HashMap::new();
        let logins = [
            (ConnectorKind::VolksbankKasselGoettingen, "demo-musterbank"),
            (ConnectorKind::TradeRepublic, "demo-depot"),
            (ConnectorKind::AmericanExpress, "demo-visa"),
        ];
        let demo_fints_state = serde_json::json!({
            "demo": true,
            "system_id": "0",
            "sec_func": "946",
            "tan_method_name": "SecureGo plus",
            "tan_medium": "",
            "bpd_version": "42",
            "versions": {
                "HKSAL": [7],
                "HKCAZ": [1],
                "HKKAZ": [7],
                "HKWPD": [6],
                "HKCCS": [1],
                "HKIPZ": [1],
                "HKCCM": [1],
                "HKCDB": [1],
                "HKCDE": [1],
                "HKCDN": [1],
                "HKCDL": [1],
                "HKEKA": [5],
                "HKVPP": [1]
            },
            "hkeka_formats": { "5": ["3"] },
            "camt_formats": ["urn:iso:std:iso:20022:tech:xsd:camt.052.001.08"],
            "pain_formats": {
                "HKCCS": ["urn:iso:std:iso:20022:tech:xsd:pain.001.001.09"],
                "HKIPZ": ["urn:iso:std:iso:20022:tech:xsd:pain.001.001.09"]
            },
            "tan_functions": [["946", "SecureGo plus"]],
            "tan_methods": {
                "946": {
                    "dk_method": "Decoupled",
                    "max_polls": 60,
                    "first_wait": 2,
                    "next_wait": 2,
                    "single_process": false
                }
            },
            "tan_function_versions": { "946": 7 },
            "tan_required": { "HKSAL": false, "HKCAZ": false, "HKCCS": true, "HKIPZ": true },
            "vop_orders": ["HKCCS", "HKIPZ"],
            "caz_storage_days": 400,
            "kaz_storage_days": 400
        })
        .to_string();
        for (kind, login) in logins {
            let d = descriptor(kind);
            let state = if kind == ConnectorKind::VolksbankKasselGoettingen {
                demo_fints_state.as_str()
            } else {
                "{}"
            };
            tx.execute(
                "INSERT INTO bank_connections(connector, display_name, login_name, bank_code, sf_symbol, state_json, last_sync_unix, sync_key, sync_origins)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, strftime('%s','now') - 3600, ?7, json_array(lower(hex(randomblob(16)))))",
                params![kind.as_str(), d.name, login, d.bank_code, d.sf_symbol, state, crate::sync_merge::key_of_connection(kind.as_str(), login, &d.bank_code)],
            )?;
            conn_ids.insert(kind, tx.last_insert_rowid());
        }
        // A few fetch-log rows so the Abruf-Protokoll window is not empty in the demo (#238).
        {
            let now_ms = crate::dates::now_ms();
            let hour = 3_600_000_i64;
            let rows: [(ConnectorKind, &str, i64, &str, &str, &str, i64); 6] = [
                (
                    ConnectorKind::VolksbankKasselGoettingen,
                    "demo-musterbank",
                    1,
                    "manual",
                    "ok",
                    "",
                    12,
                ),
                (
                    ConnectorKind::TradeRepublic,
                    "demo-depot",
                    3,
                    "automatic",
                    "ok",
                    "",
                    0,
                ),
                (
                    ConnectorKind::AmericanExpress,
                    "demo-visa",
                    6,
                    "manual",
                    "error",
                    "Zeitüberschreitung beim Verbindungsaufbau zur Bank.",
                    0,
                ),
                (
                    ConnectorKind::VolksbankKasselGoettingen,
                    "demo-musterbank",
                    27,
                    "automatic",
                    "cancelled",
                    "Automatischer Abruf übersprungen: Die Bank verlangt eine neue Freigabe.",
                    0,
                ),
                (
                    ConnectorKind::TradeRepublic,
                    "demo-depot",
                    50,
                    "manual",
                    "error",
                    "Anmeldung abgelehnt (HTTP 401). Bitte Zugangsdaten prüfen.",
                    0,
                ),
                (
                    ConnectorKind::VolksbankKasselGoettingen,
                    "demo-musterbank",
                    74,
                    "manual",
                    "ok",
                    "",
                    31,
                ),
            ];
            for (kind, _, hours_ago, source, outcome, message, imported) in rows {
                let d = descriptor(kind);
                tx.execute(
                    "INSERT INTO sync_log(ts_ms, connection_id, connection_name, source, outcome, message, imported)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![now_ms - hours_ago * hour, conn_ids[&kind], d.name, source, outcome, message, imported],
                )?;
            }
        }
        let today = crate::dates::today();
        let txs = generate(today);
        let mut acc_ids = std::collections::HashMap::new();
        for (i, spec) in DEMO_ACCOUNTS.iter().enumerate() {
            let (group, sym, order) = group_for(spec.kind);
            let gid = Vault::ensure_group(&tx, group, sym, order)?;
            let balance = spec.opening_cents;
            let bank = if spec.bank_name.is_empty() {
                descriptor(spec.connector).name
            } else {
                spec.bank_name.to_string()
            };
            tx.execute(
                "INSERT INTO accounts(connection_id, group_id, external_ref, name, bank_name, owner, iban, account_number, currency, kind,
                                      balance_cents, balance_date, sf_symbol, sort_order, initial_balance_cents)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?14, ?6, ?7, 'EUR', ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    conn_ids[&spec.connector],
                    gid,
                    spec.external_ref,
                    spec.name,
                    bank,
                    spec.iban,
                    spec.account_number,
                    spec.kind.as_str(),
                    balance,
                    crate::dates::iso(today),
                    spec.kind.sf_symbol(),
                    i as i32,
                    spec.principal_cents,
                    // a second owner, so the wealth view has people to tell apart (#280, #351)
                    if matches!(spec.external_ref, "demo-einzeltitel" | "demo-krypto") {
                        "Anton Mustermann"
                    } else {
                        "Erika Mustermann"
                    }
                ],
            )?;
            acc_ids.insert(spec.external_ref, tx.last_insert_rowid());
        }
        // One account fetched on its own a minute ago, so the header of a single fetch shows in the demo (#1716).
        tx.execute(
            "UPDATE accounts SET last_fetch_unix = strftime('%s','now') - 60 WHERE id = ?1",
            [acc_ids.values().min().copied().unwrap_or(0)],
        )?;
        // Scheduled transfers for the "Geplant" page (#240): fictional, relative to today.
        for (n, (days, name, iban, cents, purpose)) in [
            (
                6,
                "Hausverwaltung Nord",
                "DE02120300000000202051",
                85_000,
                "Miete Dezember",
            ),
            (
                12,
                "Stadtwerke München",
                "DE98701500001002233445",
                8_500,
                "Abschlag Strom Kd-Nr 482910",
            ),
            (
                23,
                "Finanzamt Musterstadt",
                "DE21520503530001234567",
                62_000,
                "Einkommensteuer Vorauszahlung Q4",
            ),
            (
                41,
                "Anna Becker",
                "DE44500105175407324931",
                15_000,
                "Anteil Weihnachtsgeschenk",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            tx.execute(
                "INSERT INTO planned_transfers(account_id, end_to_end_id, execution_date, recipient_name,
                        recipient_iban, amount_cents, purpose, created_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)",
                params![
                    acc_ids["demo-giro"],
                    format!("DEMOPLAN{n}"),
                    crate::dates::iso(today + crate::dates::days(days)),
                    name,
                    iban,
                    cents,
                    purpose
                ],
            )?;
        }
        // A submitted direct debit collection (#143): two member fees due soon.
        for (n, (name, iban, purpose)) in [
            ("Mia Beispiel", "DE50430609671001234500", "Mitgliedsbeitrag"),
            ("Jan Muster", "DE02120300000000202051", "Mitgliedsbeitrag"),
        ]
        .into_iter()
        .enumerate()
        {
            tx.execute(
                "INSERT INTO planned_transfers(account_id, end_to_end_id, execution_date, recipient_name,
                        recipient_iban, amount_cents, purpose, created_ms, kind)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1250, ?6, 0, 'debit')",
                params![
                    acc_ids["demo-giro"],
                    format!("DEMODEBIT{n}"),
                    crate::dates::iso(today + crate::dates::days(9)),
                    name,
                    iban,
                    purpose
                ],
            )?;
        }
        // Standing orders as the bank reports them (#239): rent monthly, a savings
        // transfer quarterly and a weekly payment. The monthly ones are changeable and
        // deletable (#496), the weekly one is read-only.
        for (name, iban, cents, purpose, unit, interval, day, last) in [
            (
                "Hausverwaltung Nord",
                "DE02120300000000202051",
                85_000,
                "Miete",
                "M",
                1,
                1,
                None,
            ),
            (
                "Sparverein Nord",
                "DE34200505501234567890",
                30_000,
                "Quartalssparen",
                "M",
                3,
                15,
                None,
            ),
            (
                "Fitnessstudio Mitte",
                "DE44500105175407324931",
                1_250,
                "Beitrag Kursgebühr",
                "W",
                1,
                5,
                Some("2027-06-30"),
            ),
        ] {
            tx.execute(
                "INSERT INTO standing_orders(account_id, key, order_id, recipient_name, recipient_iban,
                        amount_cents, purpose, first_date, last_date, time_unit, interval, exec_day,
                        can_change, can_delete, fetched_ms)
                 VALUES (?1, ?2, ?2, ?3, ?4, ?5, ?6, '2025-01-01', ?7, ?8, ?9, ?10, ?11, ?11, 0)",
                params![
                    acc_ids["demo-giro"],
                    format!("DEMO-{purpose}"),
                    name,
                    iban,
                    cents,
                    purpose,
                    last,
                    unit,
                    interval,
                    day,
                    // Rent and savings can be changed (as with a bank that allows it); the weekly one cannot.
                    i64::from(unit == "M"),
                ],
            )?;
        }
        // Direct debit demo (#143): creditor ID and a few member mandates.
        tx.execute(
            "INSERT INTO creditor_ids(account_id, creditor_id, updated_ms) VALUES (?1, 'DE98ZZZ09999999999', 0)",
            params![acc_ids["demo-giro"]],
        )?;
        for (name, iban, reference, signed, scheme, cents, purpose, active, last) in [
            (
                "Mia Beispiel",
                "DE50430609671001234500",
                "M-2024-001",
                "2024-03-01",
                "CORE",
                1_250,
                "Mitgliedsbeitrag",
                1,
                Some("2026-10-01"),
            ),
            (
                "Jan Muster",
                "DE02120300000000202051",
                "M-2025-014",
                "2025-01-15",
                "CORE",
                1_250,
                "Mitgliedsbeitrag",
                1,
                None,
            ),
            (
                "Muster Bau GmbH",
                "DE44500105175407324931",
                "M-2025-020",
                "2025-06-02",
                "B2B",
                25_000,
                "Wartungsvertrag",
                1,
                Some("2026-10-15"),
            ),
            (
                "Eva Probe",
                "DE38600501010007654321",
                "M-2023-007",
                "2023-09-10",
                "CORE",
                1_250,
                "Mitgliedsbeitrag",
                0,
                Some("2025-12-01"),
            ),
        ] {
            tx.execute(
                "INSERT INTO mandates(account_id, debtor_name, debtor_iban, reference, signed_date, scheme,
                        default_amount_cents, default_purpose, active, last_collected, created_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0)",
                params![
                    acc_ids["demo-giro"],
                    name,
                    iban,
                    reference,
                    signed,
                    scheme,
                    cents,
                    purpose,
                    active,
                    last
                ],
            )?;
        }
        // The market path of each depot, and the buys and sales priced on it (`depots`).
        let paths = demo_depot_paths(today);
        let prices: Vec<Vec<f64>> = depots::POSITIONS
            .iter()
            .map(|p| p.series(&paths[p.account]))
            .collect();
        let trades = depots::trades(today, &prices);
        // Depot positions: the two savings plans and a money market ETF in the ETF depot, five
        // stocks, a federal bond and a gold ETC in a depot of their own, Bitcoin and Ether (no ISIN,
        // the ticker stands in the WKN column). Their values add up to each depot's balance. So the
        // "Positionen" cards are not empty in the demo and the wealth view has several asset classes
        // and instruments to tell apart (#351).
        for (i, p) in depots::POSITIONS.iter().enumerate() {
            if p.quantity == 0.0 {
                continue;
            }
            let bought = trades.iter().filter(|t| t.pos == i && t.quantity > 0.0);
            let (shares, cost) = bought.fold((0.0, 0.0), |(q, c), t| {
                (q + t.quantity, c + t.quantity * t.price as f64)
            });
            let (current, purchase) = (p.price, (cost / shares).round() as i64);
            let prev_day = prices[i][1].round() as i64;
            let quantity = p.quantity;
            let value = (quantity * current as f64).round() as i64;
            let day = ((current - prev_day) as f64 * quantity).round() as i64;
            let gain = ((current - purchase) as f64 * quantity).round() as i64;
            tx.execute(
                "INSERT INTO holdings(account_id, isin, wkn, name, quantity, current_price_cents,
                        purchase_price_cents, value_cents, prev_day_price_cents, prev_day_value_cents,
                        profit_loss_purchase_cents, profit_loss_purchase_rel,
                        profit_loss_prev_day_cents, profit_loss_prev_day_rel)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    acc_ids[p.account],
                    p.isin,
                    p.wkn,
                    p.name,
                    quantity,
                    current,
                    purchase,
                    value,
                    prev_day,
                    value - day,
                    gain,
                    (current - purchase) as f64 / purchase as f64 * 100.0,
                    day,
                    (current - prev_day) as f64 / prev_day as f64 * 100.0
                ],
            )?;
        }
        // Two stocks have a ticker symbol, so the links that need one are there to try.
        for (isin, symbol) in [("DE0007164600", "SAP.DE"), ("DE0007236101", "SIE.DE")] {
            tx.execute(
                "INSERT INTO security_symbols(isin, symbol, source, changed_ms) VALUES (?1, ?2, 'user', ?3)",
                params![isin, symbol, crate::dates::now_ms()],
            )?;
        }
        // The demo broker reports the type of its stocks, as a connector with explicit labels
        // does; the ETFs, the bond and the gold ETC are left to the local rules.
        tx.execute(
            "INSERT INTO holding_classifications(holding_id, asset_class, instrument)
             SELECT id, 'equity', 'single' FROM holdings
             WHERE account_id = ?1 AND isin NOT IN ('DE0001102580', 'DE000A0S9GB0')",
            [acc_ids["demo-einzeltitel"]],
        )?;
        // The fixture explicitly models direct BTC/ETH custody; do not infer this from
        // an arbitrary WKN in real accounts.
        tx.execute("INSERT OR REPLACE INTO holding_classifications(holding_id,direct_crypto) SELECT id,1 FROM holdings WHERE account_id=?1", [acc_ids["demo-krypto"]])?;
        // Securities transactions of the depot (#314): one custody fee (the world ETFs accumulate).
        crate::security_transactions::upsert(
            &tx,
            acc_ids["demo-depot"],
            &crate::models::SecurityTransaction {
                external_id: "demo-st-1".into(),
                booking_date: crate::dates::iso(
                    today - crate::dates::days(depots::settled(today, 161, 1)),
                ),
                isin: "IE00B4L5Y983".into(),
                wkn: "A0RPWH".into(),
                name: "iShares Core MSCI World UCITS ETF USD (Acc)".into(),
                direction: crate::models::SecurityDirection::Fee,
                currency: "EUR".into(),
                value_cents: 12_50,
                booking_text: "Depotentgelt".into(),
                ..Default::default()
            },
        )?;
        // More securities activities for the demo (#314): the two depots show buys with fees,
        // sells, distributions with withholding tax, own fee/tax lines, a foreign-currency
        // distribution and an other-kind line. The buys and sales come from `depots`; the Giro
        // bookings that settle them are made below.
        {
            use crate::models::{SecurityDirection as D, SecurityTransaction};
            const ISHARES: (&str, &str, &str) = (
                "IE00B4L5Y983",
                "A0RPWH",
                "iShares Core MSCI World UCITS ETF USD (Acc)",
            );
            const SIEMENS: (&str, &str, &str) = ("DE0007236101", "723610", "Siemens AG");
            const APPLE: (&str, &str, &str) = ("US0378331005", "865985", "Apple Inc.");
            const MICROSOFT: (&str, &str, &str) = ("US5949181045", "870747", "Microsoft Corp.");
            struct Row {
                account: &'static str,
                days_ago: i64,
                settle_after: i64,
                direction: D,
                security: (&'static str, &'static str, &'static str),
                quantity: f64,
                price: i64,
                currency: &'static str,
                value: i64,
                fees: i64,
                taxes: i64,
                accrued: i64,
                text: &'static str,
            }
            let row = |account,
                       days_ago,
                       settle_after,
                       direction,
                       security,
                       quantity,
                       price,
                       value,
                       fees,
                       taxes,
                       accrued,
                       text| Row {
                account,
                days_ago,
                settle_after,
                direction,
                security,
                quantity,
                price,
                currency: "EUR",
                value,
                fees,
                taxes,
                accrued,
                text,
            };
            let w = "demo-depot";
            let e = "demo-einzeltitel";
            let rows = vec![
                row(
                    w,
                    120,
                    0,
                    D::Tax,
                    ISHARES,
                    0.0,
                    0,
                    3_20,
                    0,
                    0,
                    0,
                    "Vorabpauschale",
                ),
                row(
                    w,
                    95,
                    0,
                    D::Fee,
                    ISHARES,
                    0.0,
                    0,
                    0,
                    2_50,
                    0,
                    0,
                    "Fremdkostenpauschale",
                ),
                row(
                    e,
                    45,
                    0,
                    D::Tax,
                    APPLE,
                    0.0,
                    0,
                    36_50,
                    0,
                    0,
                    0,
                    "Kapitalertragsteuer",
                ),
                row(
                    e,
                    60,
                    0,
                    D::Fee,
                    SIEMENS,
                    0.0,
                    0,
                    12_50,
                    0,
                    0,
                    0,
                    "Depotentgelt",
                ),
                row(
                    e,
                    20,
                    0,
                    D::Other,
                    MICROSOFT,
                    0.0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    "Kapitalmaßnahme",
                ),
            ];
            let mut n = 1000;
            for r in rows {
                n += 1;
                let day = |d: i64| crate::dates::iso(today - crate::dates::days(d));
                let ago = depots::settled(today, r.days_ago + 1, 1);
                crate::security_transactions::upsert(
                    &tx,
                    acc_ids[r.account],
                    &SecurityTransaction {
                        external_id: format!("demo-st-{n}"),
                        booking_date: day(ago),
                        settlement_date: if r.settle_after > 0 {
                            day(depots::settled(today, ago, r.settle_after))
                        } else {
                            String::new()
                        },
                        isin: r.security.0.into(),
                        wkn: r.security.1.into(),
                        name: r.security.2.into(),
                        direction: r.direction,
                        quantity: r.quantity,
                        price_cents: r.price,
                        currency: r.currency.into(),
                        value_cents: r.value,
                        fees_cents: r.fees,
                        taxes_cents: r.taxes,
                        accrued_interest_cents: r.accrued,
                        fx_rate: (r.currency == "USD").then_some(1.08),
                        booking_text: r.text.into(),
                        ..Default::default()
                    },
                )?;
            }
            for (n, t) in trades.iter().enumerate() {
                let p = &depots::POSITIONS[t.pos];
                let day = |d: i64| crate::dates::iso(today - crate::dates::days(d));
                crate::security_transactions::upsert(
                    &tx,
                    acc_ids[p.account],
                    &SecurityTransaction {
                        external_id: format!("demo-trade-{n}"),
                        booking_date: day(t.ago),
                        settlement_date: if t.settle_after > 0 {
                            day(depots::settled(today, t.ago, t.settle_after))
                        } else {
                            String::new()
                        },
                        isin: p.isin.into(),
                        wkn: p.wkn.into(),
                        name: p.name.into(),
                        direction: if t.quantity < 0.0 { D::Sell } else { D::Buy },
                        quantity: t.quantity.abs(),
                        price_cents: t.price,
                        currency: "EUR".into(),
                        value_cents: t.value,
                        fees_cents: t.fees,
                        booking_text: t.text.into(),
                        ..Default::default()
                    },
                )?;
            }
        }
        distributions::seed(&tx, &acc_ids, today, &trades)?;
        // Valuation history of the three depots (`depot_observations`, derived into
        // `depot_values`), deterministic: each position is worth the shares it held on the day
        // (its buys and sales above) at the day's price, from its first buy; the depot total is
        // the sum of everything held, also on days a position is not reported. Each depot also shows a case the chart has to handle:
        // - Welt-Depot: fetched values for every day since its first buy, with the history of its
        //   positions and of one position sold 60 days ago; one position is not reported for three
        //   weeks.
        // - Einzeltitel-Depot: its first buy is younger, so the sum of the depots is partial before
        //   ("1 von 3 Depots"); connected a little over a year ago, the years before are imported.
        //   Its last holding is never reported.
        // - Krypto-Depot: joins last; a few gaps of one to seven days (the last value carries on),
        //   and an older stretch from an import; the fetched values win where both exist.
        {
            use crate::depot_values::observations::{
                KIND_POSITION, KIND_TOTAL, ObservedValue, SOURCE_FETCH, SOURCE_IMPORT,
                position_key, record_as,
            };
            // each day of the history and its noon, when the observations are taken
            let days: Vec<(String, i64)> = (0..=depots::HISTORY_DAYS as i64)
                .map(|ago| {
                    let date = today - crate::dates::days(ago);
                    let noon = jiff::tz::TimeZone::UTC.to_timestamp(date.at(12, 0, 0, 0));
                    (
                        crate::dates::iso(date),
                        noon.map_or(0, |t| t.as_millisecond()),
                    )
                })
                .collect();
            let value = |kind, position: &str, name: &str, ago: i64, cents: i64| ObservedValue {
                kind,
                position: position.into(),
                source_ref: String::new(),
                name: name.into(),
                currency: "EUR".into(),
                observed_ms: days[ago as usize].1,
                value_date: days[ago as usize].0.clone(),
                value_cents: cents,
            };
            let held = depots::held(&trades);
            for key in ["demo-depot", "demo-einzeltitel", "demo-krypto"] {
                let id = acc_ids[key];
                let levels = &paths[key];
                let positions: Vec<usize> = (0..depots::POSITIONS.len())
                    .filter(|&i| depots::POSITIONS[i].account == key)
                    .collect();
                let first = trades
                    .iter()
                    .filter(|t| depots::POSITIONS[t.pos].account == key)
                    .map(|t| t.ago)
                    .max()
                    .unwrap_or(0);
                let (mut fetched, mut imported) = (Vec::new(), Vec::new());
                let mut shares_held = Vec::new();
                for ago in (0..=first).rev() {
                    // a few gaps: prices are only recorded when the user refreshes them
                    // (three days, one day, two days, a week in the imported stretch)
                    if key == "demo-krypto"
                        && ((41..=43).contains(&ago)
                            || ago == 96
                            || (150..=151).contains(&ago)
                            || (261..=267).contains(&ago))
                    {
                        continue;
                    }
                    // no values on weekends, except for crypto; on an exchange holiday the price
                    // stands still but is recorded (the coverage view knows no holidays)
                    let weekend = matches!(
                        (today - crate::dates::days(ago)).weekday(),
                        jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
                    );
                    if key != "demo-krypto" && ago > 0 && weekend {
                        continue;
                    }
                    let out = match key {
                        "demo-krypto" if ago > 200 => &mut imported,
                        "demo-einzeltitel" if ago > depots::SINGLES_CONNECTED => &mut imported,
                        _ => &mut fetched,
                    };
                    let mut total = 0_i64;
                    for (k, &i) in positions.iter().enumerate() {
                        let shares = held[i][ago as usize];
                        // coverage view: one position of the Welt-Depot is not reported for
                        // three weeks and one share (SAP) for two, the last holding of the
                        // Einzeltitel-Depot never
                        if shares == 0.0 && (ago == 0 || held[i][ago as usize + 1] == 0.0) {
                            continue;
                        }
                        let p = &depots::POSITIONS[i];
                        let Some(position) = position_key(p.isin, p.name) else {
                            continue;
                        };
                        // a position sold on the day reports a 0, ending its history
                        let v = (shares * prices[i][ago as usize]).round() as i64;
                        // the total covers everything held, itemized or not
                        total += v;
                        if (key == "demo-depot" && k == 1 && (70..=90).contains(&ago))
                            || (depots::POSITIONS[i].code() == "DE0007164600"
                                && (115..=128).contains(&ago))
                            || (key == "demo-einzeltitel" && k + 1 == positions.len())
                        {
                            continue;
                        }
                        shares_held.push((position.clone(), ago, shares));
                        out.push(value(KIND_POSITION, &position, p.name, ago, v));
                    }
                    if ago == 0 {
                        // today: the balance, also of what is not itemized
                        total = tx.query_row(
                            "SELECT balance_cents FROM accounts WHERE id = ?1",
                            [id],
                            |r| r.get(0),
                        )?;
                    }
                    out.push(value(KIND_TOTAL, "", "", ago, total));
                }
                if key == "demo-depot" {
                    // an ETF held in USD, imported and no longer held, and the USD total of the
                    // same import (kept apart from the EUR depot total)
                    for ago in (300..=330_i64).rev() {
                        let usd = |kind, position: &str, name: &str, cents: i64| ObservedValue {
                            currency: "USD".into(),
                            ..value(kind, position, name, ago, cents)
                        };
                        let n = (120_000.0 * levels[ago as usize]).round() as i64;
                        let name = "iShares MSCI World UCITS ETF USD (Dist)";
                        imported.push(usd(KIND_POSITION, "IE00B0M62Q58", name, n));
                        imported.push(usd(KIND_TOTAL, "", "", n));
                    }
                }
                if key == "demo-krypto" {
                    // overlap: import values 2 % higher for the days 200..=190 that fetches also cover
                    let overlap: Vec<ObservedValue> = (190..=200_i64)
                        .filter_map(|ago| {
                            let v = value(KIND_TOTAL, "", "", ago, 0);
                            let f = fetched
                                .iter()
                                .find(|f| f.kind == KIND_TOTAL && f.value_date == v.value_date)?;
                            let value_cents = (f.value_cents as f64 * 1.02).round() as i64;
                            Some(ObservedValue { value_cents, ..v })
                        })
                        .collect();
                    imported.extend(overlap);
                }
                record_as(&tx, id, SOURCE_FETCH, &fetched)?;
                {
                    // a fetch also reports the quantity: that makes it a price of the security
                    let mut set = tx.prepare(SET_OBSERVED_QUANTITY)?;
                    for (position, ago, shares) in shares_held {
                        set.execute(params![
                            shares,
                            id,
                            position,
                            days[ago as usize].0,
                            SOURCE_FETCH
                        ])?;
                    }
                }
                record_as(&tx, id, SOURCE_IMPORT, &imported)?;
                crate::depot_values::rebuild(&tx, id, None)?;
            }
        }
        // manual loan without a bank account (#36): Stand two months ago, rates from the Giro
        // (linked by `apply_rules_inner` below)
        let car = crate::loans::create_in(
            &tx,
            &crate::loans::LoanSetup {
                name: "Autokredit".into(),
                original_cents: Some(15_000_00),
                anchor_date: crate::dates::iso(today - crate::dates::days(60)),
                anchor_balance_cents: 9_400_00,
                interest_rate_ppm: Some(49_900),
                match_expr: "Autobank".into(),
            },
        )?;
        acc_ids.insert("demo-autokredit", car);
        // Sachwerte (#87): gold and a car; gold prices come from the API
        let sachwerte = crate::assets::seed_demo(&tx, today)?;
        acc_ids.insert("demo-sachwerte", sachwerte);
        // user groups for the "Nach Gruppe" sidebar view
        for (name, sym, refs) in [
            (
                "Alltag",
                "person",
                &[
                    "demo-giro",
                    "demo-visa",
                    "demo-paypal",
                    "demo-amazon",
                    "demo-giro2",
                    "demo-autokredit",
                ][..],
            ),
            (
                "Sparen & Vorsorge",
                "chart.pie",
                &[
                    "demo-tagesgeld",
                    "demo-tagesgeld2",
                    "demo-depot",
                    "demo-einzeltitel",
                    "demo-krypto",
                    "demo-sachwerte",
                ][..],
            ),
            ("Haus", "house", &["demo-darlehen"][..]),
        ] {
            let (uuid, _) =
                crate::user_groups::find_or_create(&tx, crate::i18n::tr(name), sym, None)?;
            for r in refs {
                crate::user_groups::assign(&tx, acc_ids[r], Some(&uuid), false)?;
            }
        }
        let mut n = 0u32;
        {
            let mut ins = tx.prepare(
                "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents, currency, counterparty,
                                          counterparty_iban, purpose, booking_text, checked)
                 VALUES (?1, ?2, ?3, ?3, ?4, 'EUR', ?5, ?6, ?7, ?8, ?9)",
            )?;
            for (i, t) in txs.iter().enumerate() {
                let date = crate::dates::iso(t.date);
                // the savings plans are carried out by the depot: nothing new for the user to check
                let checked =
                    crate::dates::days_between(t.date, today) > 10 || t.booking_text == "SPARPLAN";
                ins.execute(params![
                    acc_ids[t.account],
                    format!("demo-{i}"),
                    date,
                    t.cents,
                    t.counterparty,
                    "",
                    t.purpose,
                    t.booking_text,
                    checked as i64
                ])?;
                n += 1;
            }
            // A returned direct debit (#143): Jan Muster's account was closed. Matches
            // his mandate, so the mandate list and inspector show the return hint.
            tx.execute(
                "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents, currency, counterparty,
                                          counterparty_iban, purpose, booking_text, checked, mandate_id, end_to_end_id)
                 VALUES (?1, 'demo-return', ?2, ?2, -1250, 'EUR', 'Jan Muster', 'DE02120300000000202051',
                         'Rücklastschrift AC04 Mitgliedsbeitrag', 'RÜCKLASTSCHRIFT', 0, 'M-2025-014', 'M-2025-014-20261001')",
                params![
                    acc_ids["demo-giro"],
                    crate::dates::iso(today - crate::dates::days(5))
                ],
            )?;
            n += 1;
            // Recipient IBANs on the outgoing transfers, so the transfer form has
            // known recipients to suggest (#881). Same bookings, same balances.
            for (name, iban) in [
                ("Max Mustermann", "DE83100100100532013018"),
                ("Lukas Weber", "DE13200411330811234567"),
                ("Tim Hoffmann", "DE24430609674011223344"),
                ("Hausverwaltung Nord GmbH", "DE17500105175407324932"),
                ("Hausverwaltung Nord", "DE17500105175407324932"),
            ] {
                tx.execute(
                    "UPDATE transactions SET counterparty_iban = ?2
                     WHERE counterparty = ?1 AND amount_cents < 0 AND counterparty_iban = ''",
                    params![name, iban],
                )?;
            }
        }
        // Startsaldo (#212): the card reports no balance; it is computed from the
        // bookings, starting with the statement balance at the start of the
        // month three months ago, calibrated to today's balance of the spec.
        let visa = acc_ids["demo-visa"];
        n += demo_pending_bookings(&tx, &acc_ids, today)?;
        n += demo_split_bookings(&tx, &acc_ids, &cats, today)?;
        n += demo_orders(&tx, visa, today)?;
        n += demo_duplicates(&tx, acc_ids["demo-giro"], today)?;
        tx.execute(
            "UPDATE accounts SET balance_derived = 1 WHERE id = ?1",
            [visa],
        )?;
        let since = (today - crate::dates::days(90)).first_of_month();
        crate::opening_balance::store(&tx, visa, Some(0), &crate::dates::iso(since))?;
        let card = DEMO_ACCOUNTS
            .iter()
            .find(|s| s.external_ref == "demo-visa")
            .map_or(0, |s| s.opening_cents);
        crate::opening_balance::calibrate_in(&tx, visa, card)?;
        // The depots are settled against the Giro: each buy, sale, distribution, fee and tax line
        // of the three depots has its booking there (the day it was settled, its amount with fees
        // and tax, in euros), linked to it. The depot sits on its own login, which the automatic
        // matching does not cross, so the demo sets the link the way a connector with a cash
        // reference does.
        {
            use crate::models::SecurityDirection as D;
            let giro = acc_ids["demo-giro"];
            let mut ins = tx.prepare(
                "INSERT INTO transactions(account_id, external_id, booking_date, value_date, amount_cents, currency,
                                          counterparty, counterparty_iban, purpose, booking_text, checked)
                 VALUES (?1, ?2, ?3, ?3, ?4, 'EUR', ?5, '', ?6, ?7, 1)",
            )?;
            for depot in ["demo-depot", "demo-einzeltitel", "demo-krypto"] {
                for t in crate::security_transactions::list(&tx, acc_ids[depot])? {
                    let eur = |cents: i64| match t.fx_rate {
                        Some(fx) if t.currency != "EUR" => (cents as f64 / fx).round() as i64,
                        _ => cents,
                    };
                    let cents = match t.direction {
                        D::Buy => -(t.value_cents + t.fees_cents + t.accrued_interest_cents),
                        D::Sell => t.value_cents - t.fees_cents - t.taxes_cents,
                        D::Dividend => eur(t.value_cents - t.taxes_cents),
                        D::Fee => -(t.value_cents + t.fees_cents),
                        D::Tax => -(t.value_cents + t.taxes_cents),
                        _ => 0,
                    };
                    if cents == 0 {
                        continue;
                    }
                    let code = if t.isin.is_empty() { &t.wkn } else { &t.isin };
                    let qty = format!("{} Stk", t.quantity);
                    let (counterparty, purpose, text) = match t.direction {
                        D::Buy if t.booking_text == "Sparplan" => {
                            (t.name.clone(), "Sparplan".to_string(), "SPARPLAN")
                        }
                        D::Buy => (
                            t.name.clone(),
                            format!("Wertpapierkauf {code} {qty}"),
                            "WERTPAPIERE",
                        ),
                        D::Sell => (
                            t.name.clone(),
                            format!("Wertpapierverkauf {code} {qty}"),
                            "WERTPAPIERE",
                        ),
                        D::Dividend => (
                            // a fund's name as counterparty would classify the credit as an
                            // investment, not as income
                            if t.booking_text.starts_with("Ausschüttung") {
                                "Musterbank Depot".to_string()
                            } else {
                                t.name.clone()
                            },
                            format!("{} {code} {qty}", t.booking_text),
                            "ERTRAG",
                        ),
                        _ => (
                            "Musterbank Depot".to_string(),
                            format!("{} {}", t.booking_text, t.name),
                            "ENTGELT",
                        ),
                    };
                    let date = if t.settlement_date.is_empty() {
                        &t.booking_date
                    } else {
                        &t.settlement_date
                    };
                    ins.execute(params![
                        giro,
                        format!("demo-depot-{}", t.id),
                        date,
                        cents,
                        counterparty,
                        purpose,
                        text
                    ])?;
                    n += 1;
                    tx.execute(
                        "UPDATE security_transactions SET cash_transaction_id = ?1 WHERE id = ?2",
                        params![tx.last_insert_rowid(), t.id],
                    )?;
                }
            }
        }
        // Offline account (#679, #81): cash kept by hand, no bank connection. Its balance is the
        // Startsaldo plus the bookings below.
        let cash = crate::offline::create_in(&tx, "Bargeld", AccountKind::Cash, "EUR", 120_00)?;
        for (days_ago, cents, who, purpose) in [
            (12, 15_00, "Taschengeld", ""),
            (9, -24_50, "Tierfutter Müller", "Katzenfutter"),
            (6, 80_00, "Geldautomat", "Abhebung vom Girokonto"),
            (4, -12_40, "Wochenmarkt", "Obst und Gemüse"),
            (2, -3_80, "Bäckerei Sonnenschein", "Brötchen"),
        ] {
            let day = crate::dates::iso(today - crate::dates::days(days_ago));
            let setup = crate::offline::ManualBookingSetup {
                booking_date: day,
                amount_cents: cents,
                counterparty: who.into(),
                purpose: purpose.into(),
                category_id: None,
                note: String::new(),
            };
            crate::offline::insert_booking(&tx, cash, &setup, None)?;
            n += 1;
        }
        crate::opening_balance::refresh(&tx, cash)?;
        let (everyday, _) =
            crate::user_groups::find_or_create(&tx, crate::i18n::tr("Alltag"), "person", None)?;
        crate::user_groups::assign(&tx, cash, Some(&everyday), false)?;
        // Offline savings account with automatic interest (#1785): the terms are seeded
        // here, the credit that fell due is booked after the commit like on a real start.
        let savings =
            crate::offline::create_in(&tx, "Notgroschen", AccountKind::Savings, "EUR", 1_000_000)?;
        tx.execute(
            "INSERT INTO savings_terms(account_id, rate_ppm, interval, start_date, active, updated_ms)
             VALUES (?1, 27500, 'monthly', ?2, 1, 0)",
            params![
                savings,
                crate::dates::iso(today - crate::dates::days(70))
            ],
        )?;
        let (savings_group, _) = crate::user_groups::find_or_create(
            &tx,
            crate::i18n::tr("Sparen & Vorsorge"),
            "chart.pie",
            None,
        )?;
        crate::user_groups::assign(&tx, savings, Some(&savings_group), false)?;
        crate::opening_balance::refresh(&tx, savings)?;
        Vault::apply_rules_inner(&tx, true)?;
        demo_documents(&tx, today)?;
        demo_tags(&tx)?;
        // Demo credit card with a line; the bank's "available" amount is lower than line + balance
        // because of unbooked items (#2626).
        tx.execute(
            "UPDATE accounts SET credit_limit_cents = 500000, available_credit_cents = 240000 \
             WHERE external_ref = 'demo-visa'",
            [],
        )?;
        tx.commit()?;
        drop(db);
        // The started account books its due credit like every later app start would.
        let credits = self.book_savings_interest(None)?;
        Ok(n + credits)
    }
}

/// The daily prices of the coins in the demo's Krypto-Depot, the ones its trades and values rest on.
pub(crate) struct CoinPrices(Vec<(&'static str, Vec<f64>)>);

impl CoinPrices {
    /// `None` in a vault without the demo depot.
    pub(crate) fn of(conn: &rusqlite::Connection) -> CoreResult<Option<Self>> {
        let demo: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM accounts WHERE external_ref = 'demo-krypto')",
            [],
            |r| r.get(0),
        )?;
        Ok(demo.then(|| {
            let paths = demo_depot_paths(crate::dates::today());
            let coins = depots::POSITIONS.iter().filter(|p| p.isin.is_empty());
            Self(
                coins
                    .map(|p| (p.wkn, p.series(&paths[p.account])))
                    .collect(),
            )
        }))
    }

    /// EUR per unit on `day` (today's when `None`), within the demo's history.
    pub(crate) fn price(&self, symbol: &str, day: Option<Date>) -> Option<f64> {
        let today = crate::dates::today();
        let ago = day.map_or(0, |d| crate::dates::days_between(d, today));
        let (_, cents) = self.0.iter().find(|(wkn, _)| *wkn == symbol)?;
        Some(cents.get(usize::try_from(ago).ok()?)? / 100.0)
    }
}

/// A deterministic, natural-looking path of a depot's value over the demo history
/// (`depots::HISTORY_DAYS`): `levels[ago]` is the value `ago` days back relative to today
/// (`levels[0]` is 1.0, so the history ends exactly at the depot's balance). Daily moves are random
/// with a volatility that changes every few weeks, now and then a sharp drop that recovers a little,
/// a weak stretch of some months (`dip`: how deep, in log terms) and its recovery, a drift so the
/// path starts at exactly `start` of today's value, and standing values on weekends unless `weekends`.
/// The market path of each depot (start, volatility, depth of the weak stretch, weekends, seed).
fn demo_depot_paths(today: Date) -> std::collections::HashMap<&'static str, Vec<f64>> {
    [
        ("demo-depot", 0.70, 0.0065, 0.22, false, 0x51F1_5EED_u64),
        ("demo-einzeltitel", 0.62, 0.011, 0.28, false, 0xA11C_E5ED),
        ("demo-krypto", 0.25, 0.03, 0.45, true, 0xC0FF_EE5D),
    ]
    .into_iter()
    .map(|(key, start, vol, dip, weekends, seed)| {
        (
            key,
            demo_depot_levels(seed, start, vol, dip, weekends, today),
        )
    })
    .collect()
}

fn demo_depot_levels(
    seed: u64,
    start: f64,
    vol: f64,
    dip: f64,
    weekends: bool,
    today: Date,
) -> Vec<f64> {
    let mut state = seed;
    let mut next = move || -> f64 {
        // splitmix64: small, deterministic, good enough for demo data
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    };
    const DAYS: usize = depots::HISTORY_DAYS;
    let open: Vec<bool> = (0..=DAYS)
        .map(|ago| weekends || depots::is_trading_day(today - crate::dates::days(ago as i64)))
        .collect();
    let trades = |ago: usize| open[ago];
    // the weak stretch: falling from 840 to 720 days back, recovered 470 days back (0 to 1)
    let weak = |ago: usize| {
        let a = ago as f64;
        let x = if !(470.0..840.0).contains(&a) {
            0.0
        } else if a >= 720.0 {
            (840.0 - a) / 120.0
        } else {
            (a - 470.0) / 250.0
        };
        x * x * (3.0 - 2.0 * x)
    };
    let active = (0..DAYS).filter(|&a| trades(a)).count().max(1);
    let drift = -start.ln() / active as f64;
    // log value from the start (index DAYS) to today (index 0), before scaling
    let mut w = vec![0.0_f64; DAYS + 1];
    let (mut regime, mut regime_left, mut rebound, mut weak_before) = (1.0_f64, 0_u32, 0_u32, 0.0);
    // the random part is pulled back towards the trend a little each day, so over the years the
    // path wanders around it instead of away from it
    let (mut trend, mut noise) = (0.0_f64, 0.0_f64);
    for ago in (0..DAYS).rev() {
        let mut r = 0.0;
        if trades(ago) {
            if regime_left == 0 {
                regime = 0.55 + 1.5 * next();
                regime_left = 15 + (next() * 40.0) as u32;
            }
            regime_left -= 1;
            let gauss = (next() + next() + next() + next() - 2.0) * 3.0_f64.sqrt();
            let mut step = regime * vol * gauss - 0.02 * noise;
            if next() < 0.007 {
                step -= (3.0 + 4.0 * next()) * vol;
                rebound = 6;
            } else if rebound > 0 {
                step += 0.5 * vol;
                rebound -= 1;
            }
            // no day moves by more than about a seventh, also on the volatile crypto path
            r = (drift + step).clamp(-0.15, 0.15) - dip * (weak(ago) - weak_before);
            weak_before = weak(ago);
            trend += drift;
            noise = w[ago + 1] + r + dip * weak(ago) - trend;
        }
        w[ago] = w[ago + 1] + r;
    }
    // pin the start: spread the miss over the trading days, so the path begins at exactly `start`
    // of today's value and weekends stay flat
    let miss = start.ln() - (w[DAYS] - w[0]);
    let mut seen = 0_usize;
    for ago in (0..DAYS).rev() {
        if trades(ago) {
            seen += 1;
        }
        w[ago] -= miss * seen as f64 / active as f64;
    }
    let today_log = w[0];
    w.iter().map(|x| (x - today_log).exp()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::ToSpan;

    fn today_iso(d: Date) -> String {
        crate::dates::iso(d)
    }
    use crate::merchants::FlowKind;
    use crate::models::BookingFilter;

    /// The transfer rule finds the other side of both demo transfers and files it like the first.
    #[test]
    fn transfer_rule_files_the_other_side_of_the_demo_transfers() {
        let d = crate::test_support::TempDir::new("demo-transfers");
        let v = Vault::open(d.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let db = v.db().unwrap();
        let found: Vec<(i64, String)> = db
            .prepare(
                "SELECT t.amount_cents, c.name FROM transactions t
                 JOIN rules r ON r.id = t.rule_id AND r.match_kind = 'counter_booking'
                 JOIN categories c ON c.id = t.category_id ORDER BY t.amount_cents",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let want = [(-250_00, "Eigene Konten"), (300_00, "Tagesgeld")];
        assert_eq!(found, want.map(|(cents, name)| (cents, name.to_string())));
    }

    #[test]
    fn demo_documents_cover_accounts_origins_and_links_with_readable_pdfs() {
        let dir = crate::test_support::TempDir::new("demo-documents");
        let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let docs = v
            .list_all_documents(crate::documents::DocumentFilter::default())
            .unwrap();
        assert_eq!(docs.len(), 12);
        let accounts: std::collections::HashSet<_> = docs.iter().map(|d| d.account_id).collect();
        assert_eq!(accounts.len(), 3);
        for bank in [false, true] {
            for linked in [false, true] {
                assert!(
                    docs.iter()
                        .any(|d| !d.source_url.is_empty() == bank
                            && d.booking_id.is_some() == linked)
                );
            }
        }
        let today = crate::dates::today();
        for d in &docs {
            let date = Date::strptime("%Y-%m-%d", &d.doc_date).unwrap();
            let age = crate::dates::days_between(date, today);
            // recent ones, and three of last year or before (the year and type filters)
            assert!(
                (0..=30).contains(&age) || (366..=800).contains(&age),
                "{age} days"
            );
            let bytes = v.get_document_bytes(d.id).unwrap();
            assert!(bytes.starts_with(b"%PDF"));
            let text = crate::documents::extract_pdf_text(&bytes);
            assert!(text.contains(&d.account_name) && text.contains(&d.doc_date));
            if let Some(booking) = d.booking_id {
                let account: i64 = v
                    .db()
                    .unwrap()
                    .query_row(
                        "SELECT account_id FROM transactions WHERE id = ?1",
                        [booking],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(d.account_id, Some(account));
            }
        }
        // Reopening / seeding an existing demo must not duplicate uploads.
        v.seed_demo_data().unwrap();
        assert_eq!(
            v.list_all_documents(crate::documents::DocumentFilter::default())
                .unwrap()
                .len(),
            12
        );
    }

    #[test]
    fn demo_payments_never_go_to_a_demo_account() {
        // #2566: the planned transfer to "Stadtwerke München" used the Girokonto's own IBAN,
        // so screenshots showed a transfer from an account to itself.
        let dir = crate::test_support::TempDir::new("demo-own-iban");
        let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let db = v.db().unwrap();
        for (table, name, iban) in [
            ("planned_transfers", "recipient_name", "recipient_iban"),
            ("standing_orders", "recipient_name", "recipient_iban"),
            ("mandates", "debtor_name", "debtor_iban"),
        ] {
            let own: Vec<String> = db
                .prepare(&format!(
                    "SELECT {name} FROM {table}
                     WHERE {iban} IN (SELECT iban FROM accounts WHERE iban <> '')"
                ))
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            assert!(own.is_empty(), "{table}: {own:?}");
        }
    }

    #[test]
    fn direction_filter_splits_income_and_expenses() {
        use crate::models::BookingDirection;
        let dir_dir = crate::test_support::TempDir::new("girocrab-test");
        let dir = dir_dir.join("v.db");
        let v = Vault::open(dir.to_string_lossy().to_string(), vec![7u8; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let page = |direction| {
            v.list_transactions(BookingFilter {
                direction,
                ..Default::default()
            })
            .unwrap()
        };
        let (all, income, expense) = (
            page(BookingDirection::All),
            page(BookingDirection::Income),
            page(BookingDirection::Expense),
        );
        assert!(income.total_count > 0 && expense.total_count > 0);
        assert!(income.transactions.iter().all(|t| t.amount_cents > 0));
        assert!(expense.transactions.iter().all(|t| t.amount_cents < 0));
        // zero-amount bookings belong to neither side
        let zero = all
            .transactions
            .iter()
            .filter(|t| t.amount_cents == 0)
            .count() as u32;
        assert_eq!(
            income.total_count + expense.total_count + zero,
            all.total_count
        );
        // page totals follow the filter
        assert_eq!(income.income_cents, all.income_cents);
        assert_eq!(income.expense_cents, 0);
        assert_eq!(expense.expense_cents, all.expense_cents);
        assert_eq!(expense.income_cents, 0);
        // the CSV export uses the same filter
        let csv = v
            .export_bookings_csv(BookingFilter {
                direction: BookingDirection::Income,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(csv.lines().count() as u32, income.total_count + 1);
    }

    #[test]
    fn demo_depot_has_positions_matching_its_balance() {
        let dir_dir = crate::test_support::TempDir::new("girocrab-test");
        let dir = dir_dir.join("v.db");
        let v = Vault::open(dir.to_string_lossy().to_string(), vec![7u8; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let depot = v
            .list_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.name == "Welt-Depot ETF")
            .unwrap();
        let holdings = v.list_holdings(depot.id).unwrap();
        assert_eq!(holdings.len(), 3);
        let sum: i64 = holdings.iter().map(|h| h.value_cents).sum();
        assert_eq!(sum, depot.balance_cents);
        // the ETFs by rule, the single stocks of the second depot as its broker reports them (#351)
        use crate::asset_classification::{AssetClass, ClassificationSource, InstrumentKind};
        let etfs = v.classified_assets(depot.id).unwrap();
        assert!(
            etfs.iter()
                .all(|a| a.classification.instrument == InstrumentKind::Etf)
        );
        // same wrapper, different exposure: two equity ETFs and one money market ETF
        let classes = |class: AssetClass| {
            etfs.iter()
                .filter(|a| a.classification.asset_class == class)
                .count()
        };
        assert_eq!(classes(AssetClass::Equity), 2);
        assert_eq!(classes(AssetClass::Cash), 1);
        let stocks = v
            .list_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.name == "Einzeltitel-Depot")
            .unwrap();
        let singles = v.classified_assets(stocks.id).unwrap();
        assert_eq!(singles.len(), 7);
        let sum: i64 = singles.iter().map(|a| a.holding.value_cents).sum();
        assert_eq!(sum, stocks.balance_cents);
        assert!(
            singles
                .iter()
                .all(|a| a.classification.security_key.is_some())
        );
        let of = |class: AssetClass, instrument: InstrumentKind, source: ClassificationSource| {
            singles
                .iter()
                .filter(|a| {
                    a.classification.asset_class == class
                        && a.classification.instrument == instrument
                        && a.classification.asset_class_source == source
                })
                .count()
        };
        use ClassificationSource::{Import, Rule};
        assert_eq!(
            of(AssetClass::Equity, InstrumentKind::SingleSecurity, Import),
            5
        );
        assert_eq!(
            of(AssetClass::Bond, InstrumentKind::SingleSecurity, Rule),
            1
        );
        assert_eq!(of(AssetClass::Commodity, InstrumentKind::EtcEtn, Rule), 1);
    }

    #[test]
    fn category_totals_follow_account_and_status_filters() {
        let dir_dir = crate::test_support::TempDir::new("girocrab-test");
        let dir = dir_dir.join("v.db");
        let v = Vault::open(dir.to_string_lossy().to_string(), vec![7u8; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let sum = |cats: &[crate::Category]| -> (i64, u32) {
            cats.iter().filter(|c| c.depth == 0).fold((0, 0), |a, c| {
                (a.0 + c.total_cents, a.1 + c.transaction_count)
            })
        };
        let all = v.list_categories(None, None).unwrap();
        // no filter = same as the plain listing
        let same = v
            .list_categories_filtered(None, None, vec![], None, crate::BookingDirection::All)
            .unwrap();
        assert_eq!(sum(&all), sum(&same));
        // account filter: the parts add up to the whole
        let accounts = v.list_accounts().unwrap();
        let (mut total, mut count) = (0, 0);
        for a in &accounts {
            let part = v
                .list_categories_filtered(
                    None,
                    None,
                    vec![a.id],
                    None,
                    crate::BookingDirection::All,
                )
                .unwrap();
            let (t, n) = sum(&part);
            total += t;
            count += n;
        }
        // uncategorised bookings are not part of the tree, so the parts never exceed the whole
        assert_eq!((total, count), sum(&all));
        // status filter: checked + new = everything
        let (t1, n1) = sum(&v
            .list_categories_filtered(None, None, vec![], Some(true), crate::BookingDirection::All)
            .unwrap());
        let (t0, n0) = sum(&v
            .list_categories_filtered(
                None,
                None,
                vec![],
                Some(false),
                crate::BookingDirection::All,
            )
            .unwrap());
        assert_eq!((t1 + t0, n1 + n0), sum(&all));
        // direction filter: income + expenses = everything (no zero-amount bookings in the demo)
        let inc = sum(&v
            .list_categories_filtered(None, None, vec![], None, crate::BookingDirection::Income)
            .unwrap());
        let exp = sum(&v
            .list_categories_filtered(None, None, vec![], None, crate::BookingDirection::Expense)
            .unwrap());
        assert!(inc.0 > 0 && exp.0 < 0);
        assert_eq!((inc.0 + exp.0, inc.1 + exp.1), sum(&all));
        // marking everything checked moves all bookings to the "checked" side
        let ids: Vec<i64> = v
            .list_transactions(BookingFilter {
                limit: 1000,
                ..Default::default()
            })
            .unwrap()
            .transactions
            .iter()
            .map(|b| b.id)
            .collect();
        v.set_checked_for_ids(ids, true).unwrap();
        let (_, only_new) = sum(&v
            .list_categories_filtered(
                None,
                None,
                vec![],
                Some(false),
                crate::BookingDirection::All,
            )
            .unwrap());
        assert_eq!(only_new, 0);
        assert_eq!(
            sum(&v
                .list_categories_filtered(
                    None,
                    None,
                    vec![],
                    Some(true),
                    crate::BookingDirection::All
                )
                .unwrap()),
            sum(&all)
        );
    }

    #[test]
    fn demo_seed_tags_bookings_across_categories() {
        let dir = crate::test_support::TempDir::new("girocrab-test");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![7u8; 32],
        )
        .unwrap();
        v.seed_demo_data().unwrap();
        let tags: Vec<(String, u32)> = v
            .list_tags()
            .unwrap()
            .into_iter()
            .map(|t| (t.name, t.booking_count))
            .collect();
        let names: Vec<&str> = tags.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names.len(), DEMO_TAGS.len());
        assert_eq!(names[..3], ["Auto", "Urlaub", "Familie"]);
        // every tag with patterns finds bookings; the last two stay unused
        for ((name, n), (_, _, cps, purposes)) in tags.iter().zip(DEMO_TAGS.iter()) {
            assert_eq!(
                *n > 0,
                !cps.is_empty() || !purposes.is_empty(),
                "{name}: {n}"
            );
        }
        // only the rental car carries two tags
        let all = v
            .list_transactions(Default::default())
            .unwrap()
            .transactions;
        let doubles: Vec<_> = all.iter().filter(|b| b.tags.len() > 1).collect();
        assert!(
            doubles.iter().all(|b| b.counterparty.starts_with("Sixt")),
            "{doubles:?}"
        );
        // the rental car carries two tags
        let both = v
            .list_transactions(crate::models::BookingFilter {
                tag_ids: v.list_tags().unwrap()[..2].iter().map(|t| t.id).collect(),
                ..Default::default()
            })
            .unwrap()
            .transactions;
        assert!(both.iter().any(|b| b.counterparty.starts_with("Sixt")));
        assert!(both.iter().all(|b| b.tags.len() >= 2));
    }

    #[test]
    fn demo_depots_have_activities_and_linked_savings_plan_buys() {
        use crate::models::SecurityDirection as D;
        let dir_dir = crate::test_support::TempDir::new("girocrab-test");
        let v = Vault::open(
            dir_dir.join("v.db").to_string_lossy().to_string(),
            vec![7u8; 32],
        )
        .unwrap();
        v.seed_demo_data().unwrap();
        let accounts = v.list_accounts().unwrap();
        let id = |name: &str| accounts.iter().find(|a| a.name == name).unwrap().id;
        let world = v.list_security_transactions(id("Welt-Depot ETF")).unwrap();
        let singles = v
            .list_security_transactions(id("Einzeltitel-Depot"))
            .unwrap();
        for d in [D::Buy, D::Sell, D::Dividend, D::Fee, D::Tax] {
            assert!(world.iter().any(|t| t.direction == d), "{d:?}");
        }
        for d in [D::Buy, D::Sell, D::Dividend, D::Fee, D::Tax] {
            assert!(singles.iter().any(|t| t.direction == d), "{d:?}");
        }
        assert!(singles.iter().any(|t| t.currency == "USD"));
        assert!(singles.iter().any(|t| t.direction == D::Other));
        // everything the depots settle points to its Giro booking (checked in detail below)
        assert!(
            world
                .iter()
                .filter(|t| matches!(
                    t.direction,
                    D::Buy | D::Sell | D::Dividend | D::Fee | D::Tax
                ))
                .all(|t| t.cash_transaction_id.is_some())
        );
        assert!(
            singles.iter().any(|t| t.cash_transaction_id.is_none()),
            "the zero line"
        );
    }

    /// The depots are settled against the Giro: one booking for each buy, sale, distribution, fee
    /// and tax line, and none without such a line.
    #[test]
    fn demo_depot_activities_have_their_booking_on_the_giro() {
        use crate::models::SecurityDirection as D;
        let dir = crate::test_support::TempDir::new("demo-giro-settlement");
        let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let accounts = v.list_accounts().unwrap();
        let giro = accounts
            .iter()
            .find(|a| a.name.starts_with("Giro"))
            .map(|a| a.id);
        let lists: Vec<(&str, Vec<crate::models::SecurityTransaction>)> =
            ["Welt-Depot ETF", "Einzeltitel-Depot", "Krypto-Depot"]
                .into_iter()
                .map(|name| {
                    let acc = accounts.iter().find(|a| a.name == name).unwrap();
                    (name, v.list_security_transactions(acc.id).unwrap())
                })
                .collect();
        let db = v.db().unwrap();
        let giro = giro.unwrap_or_else(|| {
            db.query_row(
                "SELECT id FROM accounts WHERE external_ref = 'demo-giro'",
                [],
                |r| r.get(0),
            )
            .unwrap()
        });
        let booking = |id: i64| -> (String, i64, String, String, String) {
            db.query_row(
                "SELECT booking_date, amount_cents, purpose, booking_text, counterparty FROM transactions
                 WHERE id = ?1 AND account_id = ?2",
                [id, giro],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap()
        };
        let mut linked = std::collections::HashSet::new();
        for (name, list) in lists {
            for t in list {
                let fx = |cents: i64| match t.fx_rate {
                    Some(fx) if t.currency != "EUR" => (cents as f64 / fx).round() as i64,
                    _ => cents,
                };
                // sign and amount: what was paid or credited in euros, with fees and tax
                let expected = match t.direction {
                    D::Buy => -(t.value_cents + t.fees_cents),
                    D::Sell => t.value_cents - t.fees_cents - t.taxes_cents,
                    D::Dividend => fx(t.value_cents - t.taxes_cents),
                    D::Fee => -(t.value_cents + t.fees_cents),
                    D::Tax => -(t.value_cents + t.taxes_cents),
                    _ => 0,
                };
                let Some(id) = t.cash_transaction_id else {
                    assert_eq!(expected, 0, "{name} {} {:?}", t.booking_date, t.direction);
                    continue;
                };
                let (date, cents, purpose, text, who) = booking(id);
                assert!(linked.insert(id), "one booking for two activities");
                assert_eq!(
                    cents, expected,
                    "{name} {} {:?}",
                    t.booking_date, t.direction
                );
                // booked on the settlement day, else the trading day
                let day = if t.settlement_date.is_empty() {
                    &t.booking_date
                } else {
                    &t.settlement_date
                };
                assert_eq!(&date, day, "{name} {:?}", t.direction);
                assert!(who == t.name || who == "Musterbank Depot");
                match (t.direction, t.booking_text.as_str()) {
                    (D::Buy, "Sparplan") => assert!(purpose == "Sparplan" && text == "SPARPLAN"),
                    (D::Buy, _) | (D::Sell, _) => {
                        let code = if t.isin.is_empty() { &t.wkn } else { &t.isin };
                        assert!(purpose.contains(code.as_str()), "{purpose}");
                        assert!(
                            purpose.contains(&format!("{} Stk", t.quantity)),
                            "{purpose}"
                        );
                        assert!(purpose.starts_with(if t.direction == D::Buy {
                            "Wertpapierkauf"
                        } else {
                            "Wertpapierverkauf"
                        }));
                    }
                    _ => assert!(purpose.contains(&t.booking_text), "{purpose}"),
                }
            }
        }
        // distributions and dividends count as income, buys and sales as investments
        drop(db);
        let page = v
            .list_transactions(BookingFilter {
                account_ids: vec![giro],
                limit: 10_000,
                ..Default::default()
            })
            .unwrap();
        for t in &page.transactions {
            match t.booking_text.as_str() {
                "ERTRAG" => assert_eq!(t.flow, FlowKind::Income, "{}", t.purpose),
                "SPARPLAN" => assert_eq!(t.flow, FlowKind::Investment, "{}", t.purpose),
                // the fund whose distributions are income: its sale stays an investment
                "WERTPAPIERE" if t.purpose.contains("IE00B3RBWM25") => {
                    assert_eq!(t.flow, FlowKind::Investment, "{}", t.purpose)
                }
                _ => {}
            }
        }
        let db = v.db().unwrap();
        // no securities booking on the Giro without an activity
        let all: i64 = db
            .query_row(
                "SELECT count(*) FROM transactions WHERE account_id = ?1
                   AND booking_text IN ('SPARPLAN', 'WERTPAPIERE', 'ERTRAG', 'ENTGELT')",
                [giro],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(all as usize, linked.len());
    }

    /// Every distributing security pays in each of its months of every year it was held, on the
    /// shares held that day; accumulating ETFs, the bond, gold and crypto pay nothing.
    #[test]
    fn demo_distributions_cover_every_year_the_security_was_held() {
        use crate::models::SecurityDirection as D;
        let dir = crate::test_support::TempDir::new("demo-distributions");
        let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let today = crate::dates::today();
        let list: Vec<_> = v
            .list_accounts()
            .unwrap()
            .into_iter()
            .filter(|a| a.name.ends_with("Depot") || a.name.ends_with("Depot ETF"))
            .flat_map(|a| v.list_security_transactions(a.id).unwrap())
            .collect();
        let schedule: [(&str, &[i8]); 6] = [
            ("IE00B3RBWM25", &[3, 6, 9, 12]),
            ("DE0007236101", &[2]),
            ("DE0007164600", &[5]),
            ("DE0008404005", &[5]),
            ("US5949181045", &[3, 6, 9, 12]),
            ("US0378331005", &[2, 5, 8, 11]),
        ];
        assert!(
            list.iter()
                .filter(|t| t.direction == D::Dividend)
                .all(|t| schedule.iter().any(|s| s.0 == t.isin))
        );
        for (isin, months) in schedule {
            let mine: Vec<_> = list.iter().filter(|t| t.isin == isin).collect();
            let paid: Vec<_> = mine.iter().filter(|t| t.direction == D::Dividend).collect();
            let first = mine
                .iter()
                .filter(|t| t.direction == D::Buy)
                .map(|t| crate::dates::parse_iso(&t.booking_date).unwrap())
                .min()
                .unwrap();
            // every scheduled month between the month of the first buy and this month
            let mut month = first.first_of_month();
            let mut expected = 0;
            loop {
                month = month.checked_add(1.month()).unwrap();
                if month >= today.first_of_month() {
                    break;
                }
                if !months.contains(&month.month()) {
                    continue;
                }
                expected += 1;
                let prefix = &crate::dates::iso(month)[..7];
                let found = paid.iter().filter(|t| t.booking_date.starts_with(prefix));
                assert_eq!(found.count(), 1, "{isin} {prefix}");
            }
            assert!(expected > 0 && paid.len() >= expected, "{isin}");
            for t in paid {
                let held: f64 = mine
                    .iter()
                    .filter(|u| u.booking_date <= t.booking_date)
                    .map(|u| match u.direction {
                        D::Buy => u.quantity,
                        D::Sell => -u.quantity,
                        _ => 0.0,
                    })
                    .sum();
                assert!(held > 0.0, "{isin} {}", t.booking_date);
                assert!(
                    (t.quantity - held).abs() < 1e-3,
                    "{isin} {}",
                    t.booking_date
                );
                // the fund's older payments are known only net: no amount per share, no tax
                let net_only = isin == "IE00B3RBWM25" && t.booking_date.as_str() < "2024";
                assert_eq!(t.net_only, net_only, "{isin} {}", t.booking_date);
                if net_only {
                    assert!(t.value_cents > 0 && t.price_cents == 0 && t.taxes_cents == 0);
                } else {
                    let gross = (t.quantity * t.price_cents as f64).round() as i64;
                    assert_eq!(t.value_cents, gross, "{isin} {}", t.booking_date);
                }
                assert_eq!(t.currency == "USD", isin.starts_with("US"), "{isin}");
                assert!(t.booking_date <= crate::dates::iso(today));
            }
        }
    }

    #[test]
    fn the_demo_value_paths_end_at_today_and_look_like_markets() {
        let today = jiff::civil::date(2026, 11, 17); // a Tuesday
        let calm = demo_depot_levels(7, 0.55, 0.0065, 0.2, false, today);
        let n = depots::HISTORY_DAYS;
        assert_eq!(calm.len(), n + 1);
        assert_eq!(calm[0], 1.0, "ends exactly at today's value");
        assert_eq!(
            calm,
            demo_depot_levels(7, 0.55, 0.0065, 0.2, false, today),
            "deterministic"
        );
        // standing values on weekends (13 Nov 2026 is a Friday: 14th and 15th repeat it)
        assert_eq!(calm[3], calm[4]);
        assert_eq!(calm[2], calm[3]);
        // no market on weekends is a stretch of equal values; crypto trades every day
        let crypto = demo_depot_levels(9, 0.6, 0.03, 0.4, true, today);
        assert_ne!(crypto[3], crypto[4]);
        // it moves: many changes of direction, no jump of a fifth in one day, a plausible start
        for path in [&calm, &crypto] {
            let moves: Vec<f64> = path.windows(2).map(|w| w[0].ln() - w[1].ln()).collect();
            let turns = moves.windows(2).filter(|m| m[0] * m[1] < 0.0).count();
            assert!(turns > 400, "{turns} turns");
            assert!(moves.iter().all(|m| m.abs() < 0.2));
        }
        // it starts where asked, and has a weak stretch of some months that recovers
        assert!((calm[n] - 0.55).abs() < 1e-9 && (crypto[n] - 0.6).abs() < 1e-9);
        for path in [&calm, &crypto] {
            let (before, low, after) = (path[860], path[720], path[450]);
            assert!(
                low < before * 0.9 && low < after * 0.9,
                "{before} {low} {after}"
            );
        }
    }

    #[test]
    fn demo_depots_show_partial_coverage_gaps_and_an_import_stretch() {
        let dir_dir = crate::test_support::TempDir::new("girocrab-test");
        let v = Vault::open(
            dir_dir.join("v.db").to_string_lossy().to_string(),
            vec![7u8; 32],
        )
        .unwrap();
        v.seed_demo_data().unwrap();
        let id = |name: &str| {
            v.list_accounts()
                .unwrap()
                .into_iter()
                .find(|a| a.name == name)
                .unwrap()
                .id
        };
        let (welt, einzel, krypto) = (
            id("Welt-Depot ETF"),
            id("Einzeltitel-Depot"),
            id("Krypto-Depot"),
        );
        // all three: the last value is today's, the history starts with the first purchase
        let span = depots::HISTORY_DAYS as u32 + 1;
        let all = v.depot_value_history(vec![], span).unwrap();
        assert_eq!(
            all.first().unwrap().covered_depots,
            1,
            "partial before the others join"
        );
        assert_eq!(all.last().unwrap().covered_depots, 3);
        assert!(all.iter().all(|p| p.total_depots == 3));
        // the Einzeltitel- and then the Krypto-Depot join with their first purchase
        let joins = all
            .windows(2)
            .filter(|w| w[1].covered_depots > w[0].covered_depots)
            .count();
        assert_eq!(joins, 2);
        let today = crate::dates::today();
        for (name, depot) in [("Welt", welt), ("Einzeltitel", einzel), ("Krypto", krypto)] {
            let acc = v
                .list_accounts()
                .unwrap()
                .into_iter()
                .find(|a| a.id == depot)
                .unwrap();
            let first = v
                .list_security_transactions(depot)
                .unwrap()
                .iter()
                .filter_map(|t| crate::dates::parse_iso(&t.booking_date))
                .min()
                .unwrap();
            // a value for every day from the first purchase (carried on over gaps and weekends),
            // ending at the balance
            let h = v.depot_value_history(vec![depot], span).unwrap();
            assert_eq!(h.first().unwrap().date, crate::dates::iso(first), "{name}");
            let days = crate::dates::days_between(first, today) as usize + 1;
            assert_eq!(h.len(), days, "{name}");
            assert_eq!(h.last().unwrap().value_cents, acc.balance_cents, "{name}");
        }
        // the Krypto-Depot has gaps in its fetched stretch
        let db = v.db().unwrap();
        let fetched: i64 = db
            .query_row(
                "SELECT count(*) FROM depot_values WHERE account_id = ?1 AND source = 'fetch'",
                [krypto],
                |r| r.get(0),
            )
            .unwrap();
        let imported: i64 = db
            .query_row(
                "SELECT count(*) FROM depot_values WHERE account_id = ?1 AND source = 'import'",
                [krypto],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            fetched > 100 && fetched < 201,
            "gaps in the fetched stretch: {fetched}"
        );
        assert!(imported > 100, "an imported stretch exists: {imported}");
        // where both know the total, the import states 2 % more
        let (pairs, right): (i64, i64) = db
            .query_row(
                "SELECT count(*), sum(abs(i.value_cents - f.value_cents * 1.02) <= 1)
                 FROM depot_observations i JOIN depot_observations f USING (account_id, kind, value_date)
                 WHERE i.account_id = ?1 AND i.kind = 'total' AND i.source = 'import' AND f.source = 'fetch'",
                [krypto],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!(pairs > 0 && pairs == right, "{right} of {pairs}");
    }

    #[test]
    fn demo_depots_hold_what_they_bought_and_are_valued_from_the_first_buy() {
        use crate::models::SecurityDirection as D;
        use jiff::civil::Weekday;
        let dir = crate::test_support::TempDir::new("demo-consistent");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![7u8; 32],
        )
        .unwrap();
        v.seed_demo_data().unwrap();
        let date = |s: &str| crate::dates::parse_iso(s).unwrap();
        for name in ["Welt-Depot ETF", "Einzeltitel-Depot", "Krypto-Depot"] {
            let acc = v
                .list_accounts()
                .unwrap()
                .into_iter()
                .find(|a| a.name == name)
                .unwrap();
            let list = v.list_security_transactions(acc.id).unwrap();
            let code = |isin: &str, wkn: &str| if isin.is_empty() { wkn } else { isin }.to_string();
            let trades = |c: &str| -> Vec<_> {
                list.iter()
                    .filter(|t| matches!(t.direction, D::Buy | D::Sell))
                    .filter(|t| code(&t.isin, &t.wkn) == c)
                    .collect()
            };
            // buys and sales add up to the holdings
            for h in v.list_holdings(acc.id).unwrap() {
                let c = code(&h.isin, &h.wkn);
                let held: f64 = trades(&c)
                    .iter()
                    .map(|t| match t.direction {
                        D::Sell => -t.quantity,
                        _ => t.quantity,
                    })
                    .sum();
                assert!((held - h.quantity).abs() < 1e-6, "{name} {c}: {held}");
            }
            // stocks and ETFs trade on weekdays, never before the security was issued
            let traded = |t: &&crate::models::SecurityTransaction| {
                !t.isin.is_empty() && matches!(t.direction, D::Buy | D::Sell)
            };
            for t in list.iter().filter(traded) {
                let d = date(&t.booking_date);
                assert!(!matches!(d.weekday(), Weekday::Saturday | Weekday::Sunday));
                let issued = match t.isin.as_str() {
                    "DE0001102580" => "2022-01-14",
                    _ => "2014-12-31",
                };
                assert!(
                    t.booking_date.as_str() > issued,
                    "{} {}",
                    t.isin,
                    t.booking_date
                );
            }
            // each position is valued from its first buy, at the shares bought times their price
            for p in v.depot_value_positions(acc.id).unwrap() {
                let bought = trades(&p.position);
                let Some(first) = bought.iter().min_by_key(|t| t.booking_date.clone()) else {
                    continue; // the USD import, no longer held
                };
                assert_eq!(p.first_date, first.booking_date, "{name} {}", p.position);
                let h = v
                    .position_value_history(acc.id, p.position.clone())
                    .unwrap();
                let bought = first.quantity * first.price_cents as f64;
                let diff = (h[0].value_cents as f64 - bought).abs();
                assert!(diff <= first.quantity.max(1.0), "{}: {diff}", p.position);
            }
        }
        // the savings plans: on the 1st or 15th (the next trading day), 50, 100 and then 250 euros,
        // paused for three months; a one-off investment and a partial sale besides
        let welt = v
            .list_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.name == "Welt-Depot ETF")
            .unwrap();
        let list = v.list_security_transactions(welt.id).unwrap();
        let plans: Vec<_> = list
            .iter()
            .filter(|t| t.booking_text == "Sparplan")
            .collect();
        assert!(
            plans
                .iter()
                .all(|t| matches!(date(&t.booking_date).day(), 1..=5 | 15..=19))
        );
        for euros in [50_00, 100_00, 250_00] {
            assert!(plans.iter().any(|t| t.value_cents == euros), "{euros}");
        }
        let mut ishares: Vec<_> = plans
            .iter()
            .filter(|t| t.isin == "IE00B4L5Y983")
            .map(|t| date(&t.booking_date))
            .collect();
        ishares.sort();
        let pauses = ishares
            .windows(2)
            .filter(|w| crate::dates::days_between(w[0], w[1]) > 100)
            .count();
        assert_eq!(pauses, 1);
        for text in ["Einmalanlage", "Teilverkauf"] {
            assert!(list.iter().any(|t| t.booking_text == text), "{text}");
        }
        // the Einzeltitel-Depot: Siemens and Allianz are bought by plan (Siemens' ended long ago)
        // and one-off, the other stocks only one-off
        let einzel = v
            .list_accounts()
            .unwrap()
            .into_iter()
            .find(|a| a.name == "Einzeltitel-Depot")
            .unwrap();
        let list = v.list_security_transactions(einzel.id).unwrap();
        let last_plan = |isin: &str| {
            list.iter()
                .filter(|t| t.isin == isin && t.booking_text == "Sparplan")
                .map(|t| date(&t.booking_date))
                .max()
        };
        let siemens = last_plan("DE0007236101").unwrap();
        assert!(crate::dates::days_between(siemens, crate::dates::today()) > 40);
        let allianz = last_plan("DE0008404005").unwrap();
        assert!(crate::dates::days_between(allianz, crate::dates::today()) <= 40);
        for isin in ["DE0007236101", "DE0008404005"] {
            assert!(
                list.iter()
                    .any(|t| t.isin == isin && t.booking_text == "Kauf")
            );
        }
        assert!(
            list.iter()
                .filter(|t| t.booking_text == "Sparplan")
                .all(|t| { matches!(t.isin.as_str(), "DE0007236101" | "DE0008404005") })
        );
    }

    /// The demo depots against each other: prices, buys, sales, holdings and value history.
    #[test]
    fn demo_depots_are_consistent_in_prices_activities_and_values() {
        use crate::models::SecurityDirection as D;
        use jiff::civil::Weekday;
        use std::collections::{BTreeMap, BTreeSet};
        let dir = crate::test_support::TempDir::new("demo-consistency");
        let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let today = crate::dates::today();
        let paths = demo_depot_paths(today);
        let ago = |d: &str| crate::dates::days_between(crate::dates::parse_iso(d).unwrap(), today);
        let weekday = |d: &str| {
            !matches!(
                crate::dates::parse_iso(d).unwrap().weekday(),
                Weekday::Saturday | Weekday::Sunday
            )
        };
        let open = |d: &str| depots::is_trading_day(crate::dates::parse_iso(d).unwrap());
        // every activity is booked and valued on a trading day (crypto trades any day)
        for acc in v.list_accounts().unwrap() {
            if acc.name == "Welt-Depot ETF" || acc.name == "Einzeltitel-Depot" {
                for t in v.list_security_transactions(acc.id).unwrap() {
                    assert!(open(&t.booking_date), "{} {}", t.name, t.booking_date);
                    let value = &t.settlement_date;
                    assert!(value.is_empty() || open(value), "{} {value}", t.name);
                }
            }
        }
        let issued = |isin: &str| match isin {
            "DE0001102580" => "2022-01-14",
            _ => "2014-12-31",
        };
        for name in ["Welt-Depot ETF", "Einzeltitel-Depot", "Krypto-Depot"] {
            let acc = v
                .list_accounts()
                .unwrap()
                .into_iter()
                .find(|a| a.name == name)
                .unwrap();
            let crypto = name == "Krypto-Depot";
            let list = v.list_security_transactions(acc.id).unwrap();
            let mut totals: BTreeMap<String, i64> = BTreeMap::new();
            // shares held times price of everything held, per day
            let mut held_worth: BTreeMap<String, i64> = BTreeMap::new();
            for (i, p) in depots::POSITIONS.iter().enumerate().filter(|(_, p)| {
                p.account
                    == ["demo-depot", "demo-einzeltitel", "demo-krypto"][[
                        "Welt-Depot ETF",
                        "Einzeltitel-Depot",
                        "Krypto-Depot",
                    ]
                    .iter()
                    .position(|n| *n == name)
                    .unwrap()]
            }) {
                let code = p.code();
                let prices = p.series(&paths[p.account]);
                let mine: Vec<_> = list
                    .iter()
                    .filter(|t| matches!(t.direction, D::Buy | D::Sell))
                    .filter(|t| (if t.isin.is_empty() { &t.wkn } else { &t.isin }) == code)
                    .collect();
                // the activities: trading days (crypto any day), after the issue, priced like the
                // day in the price history (1 cent), shares times price = amount (2 cents: the
                // shares of a savings plan are rounded to four digits), fees apart, in EUR
                for t in &mine {
                    assert!(
                        crypto || weekday(&t.booking_date),
                        "{code} {}",
                        t.booking_date
                    );
                    assert!(
                        t.booking_date.as_str() > issued(&t.isin),
                        "{code} {}",
                        t.booking_date
                    );
                    let price = prices[ago(&t.booking_date) as usize];
                    assert!(
                        (t.price_cents as f64 - price).abs() <= 1.0,
                        "{code} {}: {price}",
                        t.booking_date
                    );
                    let value = t.quantity * t.price_cents as f64;
                    assert!(
                        (value - t.value_cents as f64).abs() <= 2.0,
                        "{code} {}",
                        t.booking_date
                    );
                    assert_eq!(t.currency, "EUR", "{code}");
                    // savings plans carry the marker, single buys do not
                    let first_plan = mine
                        .iter()
                        .filter(|u| u.booking_text == "Sparplan")
                        .map(|u| u.booking_date.clone())
                        .min();
                    let plan = depots::PLANS.iter().any(|pl| pl.pos == i);
                    match (t.direction, t.booking_text.as_str()) {
                        (D::Buy, "Sparplan") => {
                            assert!(
                                plan && (t.value_cents % 25_00 == 0
                                    || Some(&t.booking_date) == first_plan.as_ref()),
                                "{code} {}",
                                t.booking_date
                            )
                        }
                        (D::Buy, "Kauf" | "Einmalanlage")
                        | (D::Sell, "Verkauf" | "Teilverkauf") => {
                            // single buys of shares and coins are whole shares (the first plan
                            // execution makes up the exact holding)
                            assert!(
                                crypto
                                    || p.isin.is_empty()
                                    || t.quantity.fract() == 0.0
                                    || t.booking_text == "Einmalanlage"
                                    || p.account == "demo-depot",
                                "{code} {}",
                                t.booking_date
                            );
                        }
                        (d, text) => panic!("{code} {d:?} {text}"),
                    }
                }
                // the holdings day by day: never negative, a sale never above them, today's
                // holdings are the buys minus the sales
                let mut order = mine.clone();
                order.sort_by_key(|t| (t.booking_date.clone(), t.direction == D::Sell));
                let mut held = 0.0_f64;
                let mut on: BTreeMap<String, f64> = BTreeMap::new();
                for t in &order {
                    held += if t.direction == D::Sell {
                        -t.quantity
                    } else {
                        t.quantity
                    };
                    assert!(held > -1e-6, "{code} {}", t.booking_date);
                    on.insert(t.booking_date.clone(), held);
                }
                let holding = v
                    .list_holdings(acc.id)
                    .unwrap()
                    .into_iter()
                    .find(|h| (if h.isin.is_empty() { &h.wkn } else { &h.isin }) == code);
                assert!(
                    (held - holding.as_ref().map_or(0.0, |h| h.quantity)).abs() < 1e-6,
                    "{code}"
                );
                // the cost price: the buys' prices weighted by their shares
                if let Some(h) = holding {
                    let buys: Vec<_> = mine.iter().filter(|t| t.direction == D::Buy).collect();
                    let cost = buys
                        .iter()
                        .map(|t| t.quantity * t.price_cents as f64)
                        .sum::<f64>()
                        / buys.iter().map(|t| t.quantity).sum::<f64>();
                    assert!(
                        (h.purchase_price_cents as f64 - cost).abs() <= 1.0,
                        "{code}"
                    );
                }
                if crypto {
                    continue; // crypto positions have no value history of their own
                }
                for a in 0..=depots::HISTORY_DAYS as i64 {
                    let d = today_iso(today - crate::dates::days(a));
                    let shares = on.range(..=d.clone()).next_back().map_or(0.0, |x| *x.1);
                    if shares > 1e-6 {
                        *held_worth.entry(d).or_default() +=
                            (shares * prices[a as usize]).round() as i64;
                    }
                }
                // the value history: every trading day from the first buy to the last day held
                // (to the sale for a sold one), no day missing but the planned gaps, the value
                // the shares held times the price of the day
                let known: BTreeSet<String> = {
                    let db = v.db().unwrap();
                    let mut st = db
                        .prepare(
                            "SELECT value_date, value_cents, currency FROM depot_observations
                             WHERE account_id = ?1 AND kind = 'position' AND position = ?2",
                        )
                        .unwrap();
                    let rows: Vec<(String, i64, String)> = st
                        .query_map(rusqlite::params![acc.id, code], |r| {
                            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                        })
                        .unwrap()
                        .map(Result::unwrap)
                        .collect();
                    for (d, cents, cur) in &rows {
                        if cur != "EUR" {
                            continue;
                        }
                        assert!(d.as_str() > issued(code), "{code} {d}");
                        let shares = on.range(..=d.clone()).next_back().map_or(0.0, |x| *x.1);
                        let expected = (shares * prices[ago(d) as usize]).round() as i64;
                        assert_eq!(*cents, expected, "{code} {d}");
                    }
                    rows.into_iter()
                        .filter(|r| r.2 == "EUR")
                        .map(|r| r.0)
                        .collect()
                };
                let first = order.first().unwrap().booking_date.clone();
                let last = if held > 0.0 {
                    today_iso(today)
                } else {
                    order.last().unwrap().booking_date.clone()
                };
                // the Einzeltitel-Depot's last position (gold) is never reported
                if known.is_empty() {
                    assert_eq!(code, "DE000A0S9GB0");
                    continue;
                }
                let mut missing = Vec::new();
                for a in (ago(&last)..=ago(&first)).rev() {
                    let d = today_iso(today - crate::dates::days(a));
                    if weekday(&d) && !known.contains(&d) {
                        missing.push(a);
                    }
                }
                let allowed = |a: i64| {
                    (code == "IE00B3RBWM25" && (70..=90).contains(&a))
                        || (code == "DE0007164600" && (115..=128).contains(&a))
                };
                assert!(missing.iter().all(|&a| allowed(a)), "{code}: {missing:?}");
            }
            // the depot total is the worth of everything held, also what is not reported
            if !crypto {
                let db = v.db().unwrap();
                let mut st = db
                    .prepare(
                        "SELECT value_date, value_cents FROM depot_observations
                         WHERE account_id = ?1 AND kind = 'total' AND currency = 'EUR'",
                    )
                    .unwrap();
                for r in st
                    .query_map([acc.id], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                    })
                    .unwrap()
                {
                    let (d, cents) = r.unwrap();
                    totals.insert(d, cents);
                }
                for (d, cents) in totals.iter().filter(|(d, _)| ago(d) > 0) {
                    assert_eq!(held_worth.get(d), Some(cents), "{name} {d}");
                }
            }
        }
    }

    /// The trades depend on the day the demo is created: every day of three years must work.
    #[test]
    fn demo_trades_work_on_every_seed_date() {
        for n in 0..3 * 365 {
            let today = jiff::civil::date(2026, 12, 12) + crate::dates::days(n);
            let paths = demo_depot_paths(today);
            let prices: Vec<Vec<f64>> = depots::POSITIONS
                .iter()
                .map(|p| p.series(&paths[p.account]))
                .collect();
            let trades = depots::trades(today, &prices);
            for t in &trades {
                let code = depots::POSITIONS[t.pos].code();
                let sale = matches!(t.text, "Verkauf" | "Teilverkauf");
                assert_eq!(t.quantity < 0.0, sale, "{today} {code} {}", t.quantity);
                assert!(t.value > 0, "{today} {code}");
            }
            let held = depots::held(&trades);
            assert!(held.iter().flatten().all(|&q| q >= 0.0), "{today}");
        }
    }

    #[test]
    fn demo_prices_move_like_their_kind_of_security() {
        let today = jiff::civil::date(2026, 11, 17);
        let paths = demo_depot_paths(today);
        for p in depots::POSITIONS {
            let s = p.series(&paths[p.account]);
            assert_eq!(s.len(), depots::HISTORY_DAYS + 1);
            assert!((s[0] - p.price as f64).abs() < 1e-6, "{}", p.name);
            // no day moves by more than 15 %, except on the crypto path
            let jump = s
                .windows(2)
                .map(|w| (w[0] / w[1] - 1.0).abs())
                .fold(0.0, f64::max);
            let limit = if p.account == "demo-krypto" {
                0.30
            } else {
                0.15
            };
            assert!(jump < limit, "{}: {jump}", p.name);
        }
        let by = |isin: &str| {
            let p = depots::POSITIONS
                .iter()
                .find(|p| p.isin == isin || p.wkn == isin)
                .unwrap();
            p.series(&paths[p.account])
        };
        // the money market fund only climbs, 2 to 3 % a year
        let money = by("LU0290358497");
        assert!(money.windows(2).all(|w| w[0] >= w[1]));
        let years = depots::HISTORY_DAYS as f64 / 365.0;
        let yearly = (money[0] / money[depots::HISTORY_DAYS]).powf(1.0 / years) - 1.0;
        assert!((0.015..0.035).contains(&yearly), "{yearly}");
        // the bond hardly moves, gold climbs calmly, bitcoin falls deep at least once
        let range = |s: &[f64]| {
            let (lo, hi) = s
                .iter()
                .fold((f64::MAX, 0.0_f64), |(l, h), &x| (l.min(x), h.max(x)));
            hi / lo - 1.0
        };
        let bond = by("DE0001102580");
        assert!(range(&bond) < 0.12);
        // its level over the last 52 weeks, as quoted for this issue
        assert!(bond[..=364].iter().all(|p| (8_300.0..=8_700.0).contains(p)));
        let gold = by("DE000A0S9GB0");
        assert!(gold[0] > gold[depots::HISTORY_DAYS] * 1.3 && range(&gold) < 0.8);
        let btc = by("BTC");
        let mut top = 0.0_f64;
        let drawdown = btc.iter().rev().fold(0.0_f64, |d, &x| {
            top = top.max(x);
            d.max(1.0 - x / top)
        });
        assert!(drawdown > 0.4, "{drawdown}");
        // shares in the same depot do not move in step
        let (siemens, sap) = (by("DE0007236101"), by("DE0007164600"));
        let diff = |a: &[f64], b: &[f64]| {
            (0..a.len())
                .map(|i| (a[i] / b[i]).ln())
                .fold((f64::MAX, f64::MIN), |(l, h), x| (l.min(x), h.max(x)))
        };
        let (lo, hi) = diff(&siemens, &sap);
        assert!(hi - lo > 0.3, "{}", hi - lo);
    }

    #[test]
    fn demo_positions_have_prices_of_their_own_that_match_the_trades() {
        let dir = crate::test_support::TempDir::new("demo-price-series");
        let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
        v.seed_demo_data().unwrap();
        for (isin, days) in [("IE00B4L5Y983", 1000), ("DE0007164600", 200)] {
            let prices = v.security_price_series(isin.into()).unwrap();
            assert!(prices.len() > days, "{isin}: {}", prices.len());
            assert!(
                prices
                    .iter()
                    .all(|p| p.source == "bank" && p.currency == "EUR")
            );
            let marks = v.security_trade_marks(isin.into()).unwrap();
            let mut compared = 0;
            for m in marks {
                let Some(p) = prices.iter().find(|p| p.date == m.date) else {
                    continue; // fetched since later
                };
                let off = (m.price_micros - p.price_micros).abs() as f64 / p.price_micros as f64;
                assert!(off < 0.02, "{isin} {}: {off}", m.date);
                compared += 1;
            }
            assert!(compared > 0, "{isin}: no trade on a day with a price");
        }
    }

    /// The demo keeps three gaps on purpose (an ETF, a share, the crypto depot): something to
    /// fill in later. Only the daily values are missing; buys, distributions and Giro bookings stay.
    #[test]
    fn demo_data_has_three_deliberate_gaps() {
        use jiff::civil::Weekday;
        let dir = crate::test_support::TempDir::new("demo-gaps");
        let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let today = crate::dates::today();
        let accounts = v.list_accounts().unwrap();
        let db = v.db().unwrap();
        // the days of the last 300 without a value of this series
        let missing = |account: &str, kind: &str, position: &str, crypto: bool| -> Vec<i64> {
            let id = accounts.iter().find(|a| a.name == account).unwrap().id;
            (1..=300_i64)
                .filter(|&ago| {
                    let day = today - crate::dates::days(ago);
                    if !crypto && matches!(day.weekday(), Weekday::Saturday | Weekday::Sunday) {
                        return false;
                    }
                    let found: bool = db
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM depot_observations
                             WHERE account_id = ?1 AND kind = ?2 AND position = ?3
                               AND currency = 'EUR' AND value_date = ?4)",
                            rusqlite::params![id, kind, position, crate::dates::iso(day)],
                            |r| r.get(0),
                        )
                        .unwrap();
                    !found
                })
                .collect()
        };
        let weekdays = |range: std::ops::RangeInclusive<i64>| -> Vec<i64> {
            range
                .filter(|&ago| {
                    let day = today - crate::dates::days(ago);
                    !matches!(day.weekday(), Weekday::Saturday | Weekday::Sunday)
                })
                .collect()
        };
        assert_eq!(
            missing("Welt-Depot ETF", "position", "IE00B3RBWM25", false),
            weekdays(70..=90)
        );
        assert_eq!(
            missing("Einzeltitel-Depot", "position", "DE0007164600", false),
            weekdays(115..=128)
        );
        assert_eq!(
            missing("Krypto-Depot", "total", "", true),
            [41, 42, 43, 96, 150, 151, 261, 262, 263, 264, 265, 266, 267]
        );
    }

    #[test]
    fn demo_depots_show_every_case_of_the_coverage_view() {
        let dir = crate::test_support::TempDir::new("demo-coverage");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![7u8; 32],
        )
        .unwrap();
        v.seed_demo_data().unwrap();
        let all = v.depot_history_coverage(vec![]).unwrap();
        let by = |n: &str| all.iter().find(|c| c.name == n).unwrap();
        let (welt, einzel, krypto) = (
            by("Welt-Depot ETF"),
            by("Einzeltitel-Depot"),
            by("Krypto-Depot"),
        );
        assert!(welt.gaps.is_empty() && !welt.stale);
        assert_eq!(welt.foreign_currencies, vec!["USD".to_string()]);
        assert!(welt.positions.iter().any(|p| p.foreign_currency && !p.held));
        assert!(welt.positions.iter().any(|p| p.sold));
        assert!(welt.positions.iter().any(|p| p.held && !p.gaps.is_empty()));
        assert_eq!(einzel.held_without_history.len(), 1);
        assert!(krypto.crypto && !krypto.gaps.is_empty());
        let (f, i) = (&krypto.sources[0], &krypto.sources[1]);
        assert!(f.overlap_days > 0 && f.overlap_days == i.overlap_days);
    }

    #[test]
    fn demo_seed_has_sixteen_accounts_and_all_seeded_bookings() {
        let dir_dir = crate::test_support::TempDir::new("girocrab-test");
        let dir = dir_dir.join("v.db");
        let v = Vault::open(dir.to_string_lossy().to_string(), vec![7u8; 32]).unwrap();
        let seeded = v.seed_demo_data().unwrap();
        assert!(seeded >= 79, "seeded {seeded} bookings");
        let all = v
            .list_transactions(BookingFilter {
                limit: 1000,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(all.total_count, seeded);
        assert_eq!(v.account_count().unwrap(), 16);
        // #679: the offline cash account takes manual bookings and keeps its computed balance
        let accounts = v.list_accounts().unwrap();
        let cash = accounts.iter().find(|a| a.name == "Bargeld").unwrap();
        assert_eq!(
            cash.balance_cents,
            120_00 + 15_00 - 24_50 + 80_00 - 12_40 - 3_80
        );
        // #1785: the offline savings account books its due interest like a real start
        let savings = accounts.iter().find(|a| a.name == "Notgroschen").unwrap();
        assert_eq!(
            v.list_offline_account_ids().unwrap(),
            vec![cash.id, savings.id]
        );
        let savings_info = v.list_savings_accounts().unwrap();
        assert_eq!(savings_info.len(), 1);
        assert_eq!(savings_info[0].account_id, savings.id);
        assert_eq!(savings_info[0].setup.rate_ppm, 27_500);
        assert_eq!(
            savings_info[0].setup.interval,
            crate::savings::SavingsInterval::Monthly
        );
        assert!(savings_info[0].status.credited_count >= 1);
        assert_eq!(
            savings.balance_cents,
            1_000_000 + savings_info[0].status.credited_cents
        );
        let car = v.list_manual_loans().unwrap();
        assert_eq!(car.len(), 1);
        assert_eq!(car[0].status.payment_count, 2);
        assert!(car[0].status.remaining_cents < 9_400_00 - 2 * 250_00);
        let loan = accounts
            .iter()
            .find(|a| a.name == "Immobilien-Darlehen")
            .unwrap();
        assert_eq!(loan.balance_cents, -182_500_00);
        assert_eq!(loan.initial_balance_cents, Some(250_000_00));
        let giro = accounts
            .iter()
            .find(|a| a.name == "Musterbank Girokonto")
            .unwrap();
        assert_eq!(giro.balance_cents, 4_280_50);
        assert!(!giro.balance_derived);
        // #212: the card's balance is computed from a Startsaldo plus bookings
        let visa = accounts
            .iter()
            .find(|a| a.name == "Visa Gold Kreditkarte")
            .unwrap();
        assert!(visa.balance_derived);
        assert_eq!(visa.balance_cents, -642_80);
        assert!(visa.opening_balance_date.ends_with("-01"));
        assert!(visa.opening_balance_cents.is_some());
        // Loan view also shows the Giro's instalments (linked via the account number).
        let page = v
            .list_transactions(BookingFilter {
                account_ids: vec![loan.id],
                limit: 100,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page.total_count, 2);
        let cats = v.list_categories(None, None).unwrap();
        assert!(
            cats.iter()
                .any(|c| c.name == "Supermarkt" && c.transaction_count > 0)
        );
        let page = v
            .list_transactions(BookingFilter {
                search: Some("Lidl".into()),
                limit: 50,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page.total_count, 2);
        assert!(
            page.transactions
                .iter()
                .all(|t| t.category_name == "Supermarkt" && t.flow == FlowKind::Consumption)
        );
        // Private persons get a monogram, never a logo.
        let p = v
            .list_transactions(BookingFilter {
                search: Some("Laura Schneider".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(p.transactions[0].merchant.monogram, "LS");
        // A fresh personal vault gets categories + rules, but no bookings.
        let p2_dir = crate::test_support::TempDir::new("girocrab-test-own");
        let p2 = p2_dir.join("v.db");
        let own = Vault::open(p2.to_string_lossy().to_string(), vec![9u8; 32]).unwrap();
        assert!(own.seed_starter_categories().unwrap() > 30);
        assert_eq!(own.seed_starter_categories().unwrap(), 0);
        assert_eq!(own.account_count().unwrap(), 0);
        assert!(!own.has_account_history().unwrap());
        assert!(v.has_account_history().unwrap());
        let _ = std::fs::remove_file(&p2);
        // wrong key is rejected
        drop(v);
        let wrong = Vault::open(dir.to_string_lossy().to_string(), vec![8u8; 32]);
        assert!(matches!(wrong, Err(crate::error::CoreError::WrongKey)));
        let _ = std::fs::remove_file(&dir);
    }

    #[test]
    fn observed_quantities_are_set_by_key() {
        let dir = crate::test_support::TempDir::new("demo-quantity-plan");
        let path = dir.join("v.db").to_string_lossy().to_string();
        let v = Vault::open(path, vec![7u8; 32]).unwrap();
        let plan = crate::test_support::query_plan(
            &v.db().unwrap(),
            SET_OBSERVED_QUANTITY,
            params![1.0, 1, "DE0007164600", "2026-01-02", "fetch"],
        );
        assert!(
            plan.contains(
                "account_id=? AND kind=? AND position=? AND currency=? AND source=? AND value_date=?"
            ),
            "{plan}"
        );
    }

    #[test]
    fn demo_seed_has_one_possible_duplicate_of_each_kind() {
        let dir = crate::test_support::TempDir::new("demo-duplicates");
        let path = dir.join("v.db").to_string_lossy().to_string();
        let v = Vault::open(path.clone(), vec![7u8; 32]).unwrap();
        v.seed_demo_data().unwrap();
        drop(v);
        // opening the vault repairs certain duplicates by itself: these must stay
        let v = Vault::open(path, vec![7u8; 32]).unwrap();
        let pairs: Vec<_> = v
            .possible_duplicates()
            .unwrap()
            .iter()
            .map(|p| format!("{:?}: {}", p.kind, p.bank.counterparty))
            .collect();
        assert_eq!(
            pairs,
            [
                "MoneyMoney: Buchhandlung Lesezeichen",
                "Bank: Gartencenter Grünwald"
            ]
        );
    }

    #[test]
    fn demo_seed_includes_pending_and_split_bookings_following_split_rules() {
        let dir = crate::test_support::TempDir::new("demo-pending-splits");
        let v = Vault::open(
            dir.join("v.db").to_string_lossy().to_string(),
            vec![7u8; 32],
        )
        .unwrap();
        v.seed_demo_data().unwrap();
        let all = v
            .list_transactions(BookingFilter {
                limit: 1000,
                ..Default::default()
            })
            .unwrap()
            .transactions;
        let pending: Vec<_> = all.iter().filter(|b| b.is_pending).collect();
        let splits: Vec<_> = all.iter().filter(|b| b.split_count > 0).collect();
        assert!(
            pending.len() >= 2,
            "expected at least 2 pending bookings, got {}",
            pending.len()
        );
        assert!(
            splits.len() >= 2,
            "expected at least 2 split bookings, got {}",
            splits.len()
        );
        // Every pending booking uses the connector `pending-` prefix and is never split (#1662, #2368).
        for b in &pending {
            assert!(
                b.external_id.starts_with("pending-"),
                "pending booking without prefix: {}",
                b.external_id
            );
            assert_eq!(b.split_count, 0, "pending booking must not be split");
            assert!(
                v.list_transaction_splits(b.id).unwrap().is_empty(),
                "pending booking {} has split rows",
                b.id
            );
        }
        // Every split booking obeys #1662: no own category, no loan link, parts add up and carry categories.
        for b in &splits {
            assert!(!b.is_pending, "split booking must not be pending");
            assert!(
                b.category_id.is_none(),
                "split booking {} has own category_id {:?}",
                b.id,
                b.category_id
            );
            {
                let db = v.db().unwrap();
                let (cat_id, rule_id, cat_src): (Option<i64>, Option<i64>, String) = db
                    .query_row(
                        "SELECT category_id, rule_id, category_source FROM transactions WHERE id = ?1",
                        [b.id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .unwrap();
                assert_eq!(cat_id, None, "split booking {} own category_id in DB", b.id);
                assert_eq!(rule_id, None, "split booking {} own rule_id in DB", b.id);
                assert_eq!(cat_src, "none", "split booking {} category_source", b.id);
                let loan_links: i64 = db
                    .query_row(
                        "SELECT count(*) FROM loan_links WHERE transaction_id = ?1",
                        [b.id],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(loan_links, 0, "split booking {} has loan_links", b.id);
            }
            let parts = v.list_transaction_splits(b.id).unwrap();
            assert!(parts.len() >= 2);
            assert_eq!(parts.len() as u32, b.split_count);
            assert_eq!(
                parts.iter().map(|p| p.amount_cents).sum::<i64>(),
                b.amount_cents
            );
            assert!(parts.iter().all(|p| !p.uuid.is_empty()));
        }
        // One split has a neutral share (Umbuchungen) so filtering by that category shows only its share.
        let neutral_id = v
            .list_categories(None, None)
            .unwrap()
            .into_iter()
            .find(|c| c.name == "Umbuchungen")
            .unwrap()
            .id;
        let neutral_page = v
            .list_transactions(BookingFilter {
                category_id: Some(neutral_id),
                limit: 100,
                ..Default::default()
            })
            .unwrap();
        let shared = neutral_page
            .transactions
            .iter()
            .find(|b| b.split_count > 0)
            .expect("expected a split booking with a neutral share");
        assert!(shared.shown_cents.is_some());
        assert_ne!(shared.shown_cents, Some(shared.amount_cents));
        assert!(shared.parts.iter().any(|p| !p.note.is_empty()));
    }

    #[test]
    fn default_names_are_shown_in_english_but_stored_in_german() {
        use crate::i18n::{Lang, with_language};
        let dir_dir = crate::test_support::TempDir::new("girocrab-i18n");
        let dir = dir_dir.join("v.db");
        let v = Vault::open(dir.to_string_lossy().to_string(), vec![5u8; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let groups_en = with_language(Lang::En, || v.list_account_groups().unwrap());
        assert!(groups_en.iter().any(|g| g.name == "Checking accounts"));
        assert!(groups_en.iter().any(|g| g.name == "Loans"));
        let de = v.list_categories(None, None).unwrap();
        let en = with_language(Lang::En, || v.list_categories(None, None).unwrap());
        // Every starter category has an English name.
        for (d, e) in de.iter().zip(&en) {
            assert_eq!(d.id, e.id);
            assert_ne!(d.name, e.name, "{} is not translated", d.name);
        }
        let sm = en.iter().find(|c| c.name == "Supermarket").unwrap();
        assert_eq!(sm.path, "Food › Supermarket");
        // Classification still sees the stored German names.
        let filter = || BookingFilter {
            limit: 100,
            ..Default::default()
        };
        let page_de = v.list_transactions(filter()).unwrap();
        let page_en = with_language(Lang::En, || v.list_transactions(filter()).unwrap());
        let flows = |p: &crate::models::BookingPage| {
            p.transactions.iter().map(|t| t.flow).collect::<Vec<_>>()
        };
        assert_eq!(flows(&page_de), flows(&page_en));
        assert!(page_en.transactions.iter().any(|t| t.category_path
            == "Saving & investing › ETF savings plans"
            && t.flow == FlowKind::Investment));
        // Saving the unchanged English display name keeps the German default;
        // a real rename is stored as written.
        let sm_de = de.iter().find(|c| c.name == "Supermarkt").unwrap();
        with_language(Lang::En, || {
            v.update_category(
                sm_de.id,
                "Supermarket".into(),
                sm_de.parent_id,
                sm_de.sf_symbol.clone(),
                sm_de.color_hex.clone(),
            )
            .unwrap()
        });
        let after = v.list_categories(None, None).unwrap();
        assert!(
            after
                .iter()
                .any(|c| c.id == sm_de.id && c.name == "Supermarkt")
        );
        with_language(Lang::En, || {
            v.update_category(
                sm_de.id,
                "Groceries".into(),
                sm_de.parent_id,
                sm_de.sf_symbol.clone(),
                sm_de.color_hex.clone(),
            )
            .unwrap()
        });
        let after = v.list_categories(None, None).unwrap();
        assert!(
            after
                .iter()
                .any(|c| c.id == sm_de.id && c.name == "Groceries")
        );
        // Settings: `group` stays a stable id, `group_title` is localised.
        let s = with_language(Lang::En, || v.list_settings().unwrap());
        let days = s.iter().find(|e| e.key == "sync.days_back").unwrap();
        assert_eq!(days.group, "Allgemein");
        assert_eq!(days.group_title, "General");
        assert_eq!(days.label, "Period of the first fetch");
        drop(v);
        let _ = std::fs::remove_file(&dir);
    }
}

/// The starter rules on new and older vaults.
#[cfg(test)]
mod starter_rule_tests {
    use std::collections::HashMap;

    use rusqlite::params;

    use crate::rules::{RuleInput, RuleSet};
    use crate::test_support::TempDir;
    use crate::vault::Vault;

    /// The starter rules do not read a shop into a person's name (#4589): "OBI" in "Tobias".
    #[test]
    fn starter_rules_find_short_shop_names_only_as_words() {
        let d = TempDir::new("starter-words");
        let v = Vault::open(d.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
        v.seed_starter_categories().unwrap();
        let names: HashMap<i64, String> = v
            .list_categories(None, None)
            .unwrap()
            .into_iter()
            .map(|c| (c.id, c.name))
            .collect();
        let set = RuleSet::new(v.list_rules().unwrap()).unwrap();
        let category = |counterparty: &str| {
            let row = RuleInput {
                id: 0,
                account_id: 1,
                amount_cents: -10_00,
                counterparty,
                counterparty_iban: "",
                purpose: "Danke",
                booking_text: "Überweisung",
                note: "",
                currency: "EUR",
                account_iban: "",
            };
            set.categorise(&row).map(|(_, c)| names[&c].clone())
        };
        for person in [
            "Tobias Muster",
            "Robin Muster",
            "Geraldine Muster",
            "Benetton",
            "Wolters Muster",
            "Karalis Muster",
            "Shelley Muster",
            "Sixtus Muster",
            "Bayerische Beispielkasse",
        ] {
            assert_eq!(category(person), None, "{person}");
        }
        for (shop, want) in [
            ("OBI Bau- und Heimwerkermarkt", "Haushalt"),
            ("toom Baumarkt", "Haushalt"),
            ("ALDI SÜD", "Supermarkt"),
            ("NETTO-MARKEN-DISCOUNT", "Supermarkt"),
            ("Nettomarkt", "Supermarkt"),
            ("Wolt", "Lieferdienste"),
            ("Aral AG", "Tanken"),
            ("SHELL 1234", "Tanken"),
            ("Sixt GmbH & Co. Autovermietung", "Reisen"),
            ("Bayer AG", "Aktien"),
        ] {
            assert_eq!(category(shop).as_deref(), Some(want), "{shop}");
        }
    }

    /// A vault seeded with the former keywords still counts as untouched, unless the user edits one.
    #[test]
    fn older_vaults_with_the_former_keywords_are_untouched() {
        let d = TempDir::new("starter-former-words");
        let v = Vault::open(d.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
        v.seed_starter_categories().unwrap();
        let untouched = || crate::demo::is_untouched_starter(&v.db().unwrap()).unwrap();
        for (name, words) in [
            ("Aktien-Sparplan", "Bayer"),
            (
                "Supermärkte",
                "REWE|EDEKA|ALDI|LIDL|Alnatura|Kaufland|Penny|Netto",
            ),
            ("Lieferdienste", "Lieferando|Wolt"),
            ("Tanken & Laden", "Aral|Shell|Esso|EnBW|IONITY|Tesla"),
            ("Baumarkt & Möbel", "HORNBACH|OBI|BAUHAUS|IKEA|toom"),
            ("Reisen", "Hotel|Lufthansa|Booking.com|Airbnb|Sixt"),
        ] {
            v.db()
                .unwrap()
                .execute(
                    "UPDATE rules SET match_kind = 'keyword', pattern = ?2 WHERE name = ?1",
                    params![name, words],
                )
                .unwrap();
        }
        assert!(untouched());
        crate::demo::add_former_refund_starter(&v.db().unwrap()).unwrap();
        assert!(untouched());
        v.db()
            .unwrap()
            .execute(
                "UPDATE rules SET pattern = 'OBI' WHERE name = 'Baumarkt & Möbel'",
                [],
            )
            .unwrap();
        assert!(!untouched());
    }
}
