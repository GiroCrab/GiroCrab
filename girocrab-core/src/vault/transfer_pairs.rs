//! Own transfers between two accounts whose counter booking cannot be matched by IBAN: a
//! pair is recognised by opposite amount, a date window and the wording of one leg.
//! - bank ↔ payment service without IBAN (PayPal top-up / withdrawal, #302 part 2)
//! - the settlement of a credit card bill, debited from another account (#3112): card
//!   accounts mostly have no IBAN, and every bank words the settlement differently.

use std::collections::{HashMap, HashSet};

use super::Vault;
use crate::error::CoreError;
use crate::merchants::TransferReason;

/// Days between the two legs (bank vs. payment service).
const WINDOW_DAYS: i64 = 3;

/// Days between the credit on the card and the debit that pays it: 1 to 4 at comdirect,
/// 4 only over a weekend or holiday (#3112); a week leaves room for Easter and Christmas.
const CARD_WINDOW_DAYS: i64 = 7;

/// Wording of the payment-service leg that names a funding / payout.
const PAYOUT_WORDS: [&str; 10] = [
    "bankeinzug",
    "bankgutschrift",
    "banküberweisung",
    "bankuberweisung",
    "auszahlung",
    "aufladung",
    "bank deposit",
    "withdraw",
    "transfer to bank",
    "überweisung auf",
];

/// Those of them only a payout carries: a purchase can name how it was funded.
const WITHDRAWAL_WORDS: [&str; 4] = [
    "auszahlung",
    "withdraw",
    "transfer to bank",
    "überweisung auf",
];

fn has_indicator(bank_text: &str, pp_text: &str) -> bool {
    let b = bank_text.to_lowercase();
    let p = pp_text.to_lowercase();
    b.contains("paypal") || PAYOUT_WORDS.iter().any(|w| p.contains(w))
}

fn names_payout(pp_text: &str) -> bool {
    let p = pp_text.to_lowercase();
    WITHDRAWAL_WORDS.iter().any(|w| p.contains(w))
}

/// Candidate pairs: every uncategorised payment-service booking with each
/// bank booking of the opposite amount in the window. CROSS JOIN keeps the
/// payment-service accounts outermost, so `p` is read by account.
/// `any_category`: also categorised bookings, for the counter-booking rule (#3510). To it, a
/// top-up is a transfer even next to a purchase of the same amount: the purchase is the spending.
/// Last column: the text of a debit on a payment service next to a credit of the same amount, so
/// rather a purchase than a payout; either leg can be it when both accounts are services.
fn pairs_sql(any_category: bool) -> String {
    let funded = |leg: &str, currency: &str| {
        format!(
            "EXISTS (SELECT 1 FROM transactions m WHERE m.account_id = {leg}.account_id \
             AND m.id != {leg}.id AND m.deleted_ms IS NULL {currency} AND {})",
            opposite_near("m", leg, WINDOW_DAYS)
        )
    };
    let (purchase, only) = if any_category {
        let purchase = format!(
            "CASE WHEN p.amount_cents < 0 AND {} THEN p.counterparty || ' ' || p.purpose \
             WHEN b.amount_cents < 0 AND ba.kind = 'payment_service' AND {} \
             THEN b.counterparty || ' ' || b.purpose END",
            funded("p", "AND m.currency = p.currency"),
            funded("b", "AND m.currency = b.currency")
        );
        (purchase, String::new())
    } else {
        ("NULL".to_string(), format!("AND NOT {}", funded("p", "")))
    };
    format!(
        "SELECT p.id, b.id, b.counterparty || ' ' || b.purpose, p.counterparty || ' ' || p.purpose, {purchase} \
         FROM accounts pa CROSS JOIN transactions p ON p.account_id = pa.id \
         JOIN transactions b ON b.account_id != p.account_id AND {b} \
         JOIN accounts ba ON ba.id = b.account_id AND ba.deleted_ms IS NULL \
              AND ba.kind NOT IN ('loan', 'brokerage') \
         WHERE pa.kind = 'payment_service' AND pa.iban = '' AND pa.deleted_ms IS NULL \
           AND p.deleted_ms IS NULL AND b.deleted_ms IS NULL \
           {open} AND p.amount_cents != 0 \
           AND NOT (ba.kind = 'payment_service' AND ba.iban = '' AND b.id < p.id) \
           {only}",
        open = open_sql(any_category),
        b = opposite_near("b", "p", WINDOW_DAYS),
    )
}

/// Candidate card settlements: every uncategorised credit on a credit card account with
/// each debit of the same amount in the window on an account that can pay it (no other
/// card, no loan, no depot). Unlike `pairs_sql`, a purchase of the same amount on the card
/// does not rule the pair out: a card settles the sum of a billing cycle, and with a single
/// purchase in the cycle both amounts match (#3112).
fn card_pairs_sql(any_category: bool) -> String {
    format!(
        "SELECT p.id, b.id, p.amount_cents, p.counterparty || ' ' || p.purpose || ' ' || p.booking_text \
         FROM accounts pa CROSS JOIN transactions p ON p.account_id = pa.id \
         JOIN transactions b ON {b} \
         JOIN accounts ba ON ba.id = b.account_id AND ba.deleted_ms IS NULL \
              AND ba.kind NOT IN ('credit_card', 'loan', 'brokerage') \
         WHERE pa.kind = 'credit_card' AND pa.deleted_ms IS NULL \
           AND p.deleted_ms IS NULL AND b.deleted_ms IS NULL \
           {open} AND p.amount_cents > 0",
        open = open_sql(any_category),
        b = opposite_near("b", "p", CARD_WINDOW_DAYS),
    )
}

/// Which pairs count, always in the same currency: open ones for the detection on reading
/// (#4493; a booking without a currency has that of its account), for the rule those of any
/// category.
fn open_sql(any_category: bool) -> &'static str {
    if any_category {
        "AND b.currency = p.currency"
    } else {
        "AND upper(COALESCE(NULLIF(b.currency, ''), ba.currency)) \
             = upper(COALESCE(NULLIF(p.currency, ''), pa.currency)) \
         AND p.category_id IS NULL AND b.category_id IS NULL"
    }
}

/// Amount and day of every booking, read from `tx_amount_date` alone: one pass over the index
/// instead of a lookup per booking, which costs seconds on a large encrypted vault.
const AMOUNT_DAYS_SQL: &str = "SELECT amount_cents, julianday(booking_date), id FROM transactions
     WHERE amount_cents != 0";

/// Of a JSON list of id pairs, those on two own accounts with the same currency (#3510). A loan
/// account's bookings mirror the instalments; those follow their own category.
const COUNTER_SQL: &str = "SELECT p.id, b.id FROM json_each(?1) pair
     CROSS JOIN transactions p ON p.id = json_extract(pair.value, '$[0]')
     CROSS JOIN transactions b ON b.id = json_extract(pair.value, '$[1]')
     JOIN accounts pa ON pa.id = p.account_id AND pa.deleted_ms IS NULL AND pa.kind != 'loan'
     JOIN accounts ba ON ba.id = b.account_id AND ba.deleted_ms IS NULL AND ba.kind != 'loan'
     WHERE p.deleted_ms IS NULL AND b.deleted_ms IS NULL
       AND b.account_id != p.account_id AND b.currency = p.currency";

/// Every two bookings of opposite amount within `WINDOW_DAYS`, on any accounts.
fn opposite_pairs(db: &rusqlite::Connection) -> rusqlite::Result<Vec<(i64, i64)>> {
    // no day: a date that cannot be read; no negation: `i64::MIN`
    let rows: Vec<(i64, Option<f64>, i64)> = db
        .prepare(AMOUNT_DAYS_SQL)?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let mut rows: Vec<(i64, f64, i64)> = rows
        .into_iter()
        .filter_map(|(amount, day, id)| amount.checked_neg().and(Some((amount, day?, id))))
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let window = WINDOW_DAYS as f64;
    let mut pairs = Vec::new();
    for &(amount, day, id) in rows.iter().take_while(|r| r.0 < 0) {
        let from = rows.partition_point(|r| r.0 < -amount || r.0 == -amount && r.1 < day - window);
        pairs.extend(
            rows[from..]
                .iter()
                .take_while(|r| r.0 == -amount && r.1 <= day + window)
                .map(|r| (id, r.2)),
        );
    }
    Ok(pairs)
}

/// Booking `t` has the opposite amount of `of` within `window` days. The BETWEEN
/// bounds, a day wider than the window, let `tx_amount_date` find the
/// candidates; the julianday test still decides.
fn opposite_near(t: &str, of: &str, window: i64) -> String {
    let wide = window + 1;
    format!(
        "{t}.amount_cents = -{of}.amount_cents \
         AND {t}.booking_date BETWEEN date({of}.booking_date, '-{wide} days') AND date({of}.booking_date, '+{wide} days') \
         AND abs(julianday({t}.booking_date) - julianday({of}.booking_date)) <= {window}"
    )
}

/// Both legs of every candidate `(leg, counter leg, wording fits)` whose wording fits and
/// whose legs have no other candidate: a leg with two possible counterparts is left alone,
/// whatever the wording of the other candidate.
fn unique_pairs(rows: &[(i64, i64, bool)]) -> HashSet<i64> {
    let mut by_p: HashMap<i64, usize> = HashMap::new();
    let mut by_b: HashMap<i64, usize> = HashMap::new();
    for (p, b, _) in rows {
        *by_p.entry(*p).or_default() += 1;
        *by_b.entry(*b).or_default() += 1;
    }
    rows.iter()
        .filter(|(p, b, fits)| *fits && by_p[p] == 1 && by_b[b] == 1)
        .flat_map(|(p, b, _)| [*p, *b])
        .collect()
}

/// Whether a live account matches `filter` (SQL on `accounts`).
fn any_account(db: &rusqlite::Connection, filter: &str) -> rusqlite::Result<bool> {
    db.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM accounts WHERE {filter} AND deleted_ms IS NULL)"),
        [],
        |r| r.get(0),
    )
}

impl Vault {
    /// Both legs of every detected pair transfer with its reason: bank ↔ payment service
    /// (#302) and card settlement (#3112). A booking in both kinds reads as card settlement.
    pub(super) fn pair_transfers(
        db: &rusqlite::Connection,
    ) -> Result<HashMap<i64, TransferReason>, CoreError> {
        let services = Self::payment_service_transfer_ids(db)?.into_iter();
        let cards = Self::card_settlement_ids(db)?.into_iter();
        // the later entry wins: a booking in both reads as card settlement
        let pairs = services
            .map(|id| (id, TransferReason::PaymentServicePair))
            .chain(cards.map(|id| (id, TransferReason::CardSettlement)));
        Ok(pairs.collect())
    }

    /// Ids of both legs of every unambiguous, uncategorised bank ↔ payment-service
    /// transfer. Safeguards against plain purchases: a payment-service leg that
    /// has a second booking of the opposite amount in the window (the merchant
    /// debit next to the bank funding) is a funding leg, not a transfer; and a
    /// leg with more than one possible counterpart is left alone.
    fn payment_service_transfer_ids(db: &rusqlite::Connection) -> Result<HashSet<i64>, CoreError> {
        Ok(unique_pairs(&Self::service_candidates(db, false)?))
    }

    /// `(payment-service leg, bank leg, wording fits)`, see `pairs_sql`.
    pub(super) fn service_candidates(
        db: &rusqlite::Connection,
        any_category: bool,
    ) -> Result<Vec<(i64, i64, bool)>, CoreError> {
        if !any_account(db, "kind = 'payment_service' AND iban = ''")? {
            return Ok(Vec::new());
        }
        let mut st = db.prepare(&pairs_sql(any_category))?;
        let mut rows = st.query([])?;
        let mut candidates = Vec::new();
        while let Some(r) = rows.next()? {
            let (bank_text, pp_text): (String, String) = (r.get(2)?, r.get(3)?);
            // the refund of a purchase, passed on to the bank, says so
            let purchase: Option<String> = r.get(4)?;
            if purchase.is_none_or(|text| names_payout(&text)) {
                candidates.push((r.get(0)?, r.get(1)?, has_indicator(&bank_text, &pp_text)));
            }
        }
        Ok(candidates)
    }

    /// Ids of both legs of every unambiguous, uncategorised card settlement: the credit on
    /// the card carries settlement wording (`is_card_settlement`, as for the open card
    /// balance), the debit on the paying account may read anything. The wording is what
    /// tells the settlement from a refund on the card.
    fn card_settlement_ids(db: &rusqlite::Connection) -> Result<HashSet<i64>, CoreError> {
        Ok(unique_pairs(&Self::card_candidates(db, false)?))
    }

    /// `(credit on the card, debit, wording fits)`, see `card_pairs_sql`.
    pub(super) fn card_candidates(
        db: &rusqlite::Connection,
        any_category: bool,
    ) -> Result<Vec<(i64, i64, bool)>, CoreError> {
        if !any_account(db, "kind = 'credit_card'")? {
            return Ok(Vec::new());
        }
        let mut st = db.prepare(&card_pairs_sql(any_category))?;
        let rows = st
            .query_map([], |r| {
                let (amount, text): (i64, String) = (r.get(2)?, r.get(3)?);
                let settles = crate::connectors::is_card_settlement(amount, &text);
                Ok((r.get(0)?, r.get(1)?, settles))
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// The possible counter bookings (`COUNTER_SQL`) of `ids`, those of the counter bookings found
    /// and so on: how bookings of the same amount pair up depends on the whole chain.
    pub(super) fn counter_candidates(
        db: &rusqlite::Connection,
        ids: &HashSet<i64>,
    ) -> Result<Vec<(i64, i64)>, CoreError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let opposite = opposite_pairs(db)?;
        let mut near = ids.clone();
        // sorted by amount and day: one pass there and one back follow most chains to their ends
        loop {
            let before = near.len();
            for (a, b) in opposite.iter().chain(opposite.iter().rev()) {
                if near.contains(a) || near.contains(b) {
                    near.extend([*a, *b]);
                }
            }
            if near.len() == before {
                break;
            }
        }
        let pairs: Vec<_> = opposite
            .iter()
            .filter(|(a, b)| near.contains(a) || near.contains(b))
            .collect();
        let rows = db
            .prepare(COUNTER_SQL)?
            .query_map([serde_json::to_string(&pairs)?], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use crate::merchants::{FlowKind, TransferReason};
    use crate::models::*;
    use crate::test_support::TempDir;
    use crate::vault::Vault;
    use rusqlite::params;
    use std::sync::Arc;

    const GIRO_IBAN: &str = "DE89370400440532013000";

    /// The pairing runs on every booking list: it must look up the counter
    /// bookings by amount and date, never scan the table per booking.
    #[test]
    fn pairing_uses_the_amount_index() {
        let f = fx();
        let db = f.v.db().unwrap();
        let plan = crate::test_support::query_plan(&db, &super::pairs_sql(false), []);
        let by_amount = plan
            .matches("USING INDEX tx_amount_date (amount_cents=?")
            .count();
        assert_eq!(by_amount, 2, "{plan}");
        let plan = crate::test_support::query_plan(&db, &super::card_pairs_sql(false), []);
        let by_amount = plan
            .matches("USING INDEX tx_amount_date (amount_cents=?")
            .count();
        assert_eq!(by_amount, 1, "{plan}");
        let plan = crate::test_support::query_plan(&db, super::AMOUNT_DAYS_SQL, []);
        assert!(plan.contains("COVERING INDEX tx_amount_date"), "{plan}");
    }

    struct Fx {
        _d: TempDir,
        v: Arc<Vault>,
        giro: i64,
        pp: i64,
        card: i64,
        card2: i64,
    }

    fn fx() -> Fx {
        let d = TempDir::new("pp-transfer");
        let v = Vault::open(d.join("v.db").to_string_lossy().into(), vec![7u8; 32]).unwrap();
        let db = v.db().unwrap();
        db.execute(
            "INSERT INTO bank_connections(connector, display_name, login_name) VALUES ('fints:1', 'Bank', 'me')",
            [],
        )
        .unwrap();
        let con = db.last_insert_rowid();
        db.execute("INSERT INTO account_groups(name) VALUES ('G')", [])
            .unwrap();
        let group = db.last_insert_rowid();
        let mut ids = vec![];
        for (ext, name, iban, kind) in [
            ("A1", "Giro", GIRO_IBAN, "checking"),
            ("A2", "PayPal", "", "payment_service"),
            ("A3", "Visa", "", "credit_card"),
            ("A4", "Visa 2", "", "credit_card"),
        ] {
            db.execute(
                "INSERT INTO accounts(connection_id, group_id, external_ref, name, kind, iban) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![con, group, ext, name, kind, iban],
            )
            .unwrap();
            ids.push(db.last_insert_rowid());
        }
        drop(db);
        Fx {
            _d: d,
            v,
            giro: ids[0],
            pp: ids[1],
            card: ids[2],
            card2: ids[3],
        }
    }

    fn add(f: &Fx, acc: i64, ext: &str, date: &str, cents: i64, cp: &str, purpose: &str) -> i64 {
        let db = f.v.db().unwrap();
        db.execute(
            "INSERT INTO transactions(account_id, external_id, booking_date, amount_cents, counterparty, purpose, category_source) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'none')",
            params![acc, ext, date, cents, cp, purpose],
        )
        .unwrap();
        db.last_insert_rowid()
    }

    fn flow(f: &Fx, id: i64) -> FlowKind {
        f.v.list_transactions(BookingFilter::default())
            .unwrap()
            .transactions
            .into_iter()
            .find(|b| b.id == id)
            .unwrap()
            .flow
    }

    fn reason(f: &Fx, id: i64) -> Option<TransferReason> {
        let page = f.v.list_transactions(BookingFilter::default()).unwrap();
        page.transactions
            .into_iter()
            .find(|b| b.id == id)?
            .transfer_reason
    }

    fn open_ids(f: &Fx) -> Vec<i64> {
        f.v.list_transactions(BookingFilter {
            uncategorized_only: true,
            ..Default::default()
        })
        .unwrap()
        .transactions
        .into_iter()
        .map(|b| b.id)
        .collect()
    }

    #[test]
    fn paypal_top_up_and_withdrawal_are_transfers() {
        let f = fx();
        let bank_out = add(
            &f,
            f.giro,
            "g1",
            "2024-03-05",
            -50_00,
            "PayPal (Europe) S.a.r.l.",
            "Aufladung",
        );
        let pp_in = add(
            &f,
            f.pp,
            "p1",
            "2024-03-06",
            50_00,
            "Bankgutschrift",
            "Bankgutschrift",
        );
        let pp_out = add(
            &f,
            f.pp,
            "p2",
            "2024-04-10",
            -20_00,
            "Auszahlung",
            "Auszahlung auf Bankkonto",
        );
        let bank_in = add(
            &f,
            f.giro,
            "g2",
            "2024-04-12",
            20_00,
            "PayPal (Europe) S.a.r.l.",
            "Auszahlung",
        );
        for id in [bank_out, pp_in, pp_out, bank_in] {
            assert_eq!(flow(&f, id), FlowKind::Transfer);
            assert!(!open_ids(&f).contains(&id));
        }
    }

    #[test]
    fn paypal_purchase_is_not_a_transfer() {
        let f = fx();
        // Bank funds the payment; PayPal shows funding plus the merchant debit.
        let bank = add(
            &f,
            f.giro,
            "g1",
            "2024-03-05",
            -30_00,
            "PayPal (Europe) S.a.r.l.",
            "Shop 1234",
        );
        let fund = add(
            &f,
            f.pp,
            "p1",
            "2024-03-05",
            30_00,
            "Bankgutschrift",
            "Bankgutschrift",
        );
        let shop = add(
            &f,
            f.pp,
            "p2",
            "2024-03-05",
            -30_00,
            "Shop GmbH",
            "Bestellung",
        );
        for id in [bank, fund, shop] {
            assert_ne!(flow(&f, id), FlowKind::Transfer);
            assert!(open_ids(&f).contains(&id));
        }
    }

    #[test]
    fn explicit_category_is_kept() {
        let f = fx();
        let bank = add(
            &f,
            f.giro,
            "g1",
            "2024-03-05",
            -50_00,
            "PayPal (Europe) S.a.r.l.",
            "Aufladung",
        );
        let pp = add(
            &f,
            f.pp,
            "p1",
            "2024-03-06",
            50_00,
            "Bankgutschrift",
            "Bankgutschrift",
        );
        let db = f.v.db().unwrap();
        db.execute("INSERT INTO categories(name) VALUES ('Hobby')", [])
            .unwrap();
        let cat = db.last_insert_rowid();
        db.execute(
            "UPDATE transactions SET category_id = ?1, category_source = 'manual' WHERE id = ?2",
            params![cat, bank],
        )
        .unwrap();
        drop(db);
        assert_ne!(flow(&f, bank), FlowKind::Transfer);
        assert_ne!(flow(&f, pp), FlowKind::Transfer);
    }

    /// A card bill paid six days later from the current account (#3112). Neither text
    /// names a settlement the classifier knows; the card's credit only reads "Ausgleich".
    /// The only purchase of the cycle has the same amount and does not rule the pair out.
    #[test]
    fn card_settlement_pair_is_a_transfer() {
        let f = fx();
        let buy = add(&f, f.card, "c1", "2026-03-28", -45_90, "Shop", "Kauf");
        let card = add(&f, f.card, "c2", "2026-03-31", 45_90, "", "AUSGLEICH");
        let giro = add(&f, f.giro, "g1", "2026-04-06", -45_90, "Bank", "Karte 03");
        for id in [card, giro] {
            assert_eq!(reason(&f, id), Some(TransferReason::CardSettlement));
            assert!(!open_ids(&f).contains(&id));
        }
        assert_eq!(flow(&f, buy), FlowKind::Consumption);
    }

    /// #4493: 100 USD and 100 EUR are not the same money.
    #[test]
    fn pairs_need_the_same_currency() {
        let f = fx();
        let payout = add(&f, f.pp, "p1", "2026-05-04", -10_000, "", "Auszahlung");
        let sale = add(&f, f.giro, "b1", "2026-05-05", 10_000, "Käufer", "Fahrrad");
        let settled = add(&f, f.card, "c1", "2026-06-08", 4_400, "", "AUSGLEICH");
        let repair = add(&f, f.giro, "b2", "2026-06-10", -4_400, "Werkstatt", "Rad");
        let set_currency = |currency: &str| {
            f.v.db()
                .unwrap()
                .execute(
                    "UPDATE transactions SET currency = ?1 WHERE id IN (?2, ?3)",
                    params![currency, payout, settled],
                )
                .unwrap();
        };
        set_currency("USD");
        assert_eq!(flow(&f, sale), FlowKind::Income);
        assert_eq!(flow(&f, repair), FlowKind::Consumption);
        for id in [payout, sale, settled, repair] {
            assert_eq!(reason(&f, id), None);
        }
        // the same bookings in one currency are transfers; an empty one is that of the account
        for currency in ["EUR", ""] {
            set_currency(currency);
            for id in [payout, sale, settled, repair] {
                assert_eq!(flow(&f, id), FlowKind::Transfer, "{currency:?}");
            }
        }
    }

    /// A refund on the card is no settlement, though a debit of its amount is near.
    #[test]
    fn card_refund_is_not_a_settlement() {
        let f = fx();
        let refund = add(&f, f.card, "c1", "2026-03-10", 19_99, "Shop", "Retoure");
        let giro = add(&f, f.giro, "g1", "2026-03-12", -19_99, "Verein", "Beitrag");
        for id in [refund, giro] {
            assert_ne!(flow(&f, id), FlowKind::Transfer);
        }
    }

    /// A purchase of the same amount on another card does not pay this card's bill, so the
    /// debit still settles it; two debits that could pay it leave the pair alone.
    #[test]
    fn card_settlement_needs_one_paying_debit() {
        let f = fx();
        let card = add(&f, f.card, "c1", "2026-05-29", 120_00, "", "LASTSCHRIFT");
        let other = add(&f, f.card2, "d1", "2026-05-30", -120_00, "Hotel", "Zimmer");
        let giro = add(&f, f.giro, "g1", "2026-06-01", -120_00, "Bank", "Karte 05");
        for id in [card, giro] {
            assert_eq!(reason(&f, id), Some(TransferReason::CardSettlement));
        }
        assert_eq!(flow(&f, other), FlowKind::Consumption);
        let twin = add(&f, f.giro, "g2", "2026-06-03", -120_00, "Haus", "Miete");
        for id in [card, giro, twin] {
            assert_ne!(flow(&f, id), FlowKind::Transfer);
        }
    }
}
