//! Possible duplicates between a bank booking and an imported MoneyMoney row
//! that the automatic matching kept apart (different text, a day apart, a
//! duplicate from an older version). The user sees the pairs and merges or
//! dismisses each one; nothing is merged automatically.
//!
//! A pair: same account and amount, booking dates at most [`WINDOW_DAYS`]
//! apart, one row from the bank (not `mm-…`, not a reservation) and one
//! imported from MoneyMoney and not yet taken over (`mm-…`). Merging keeps the
//! imported row (its category, note and check mark) under the bank's id and
//! with the bank's texts – later fetches deliver them anyway – and removes the
//! bank row, as the automatic repair does (`merge_synced_twin`).
//!
//! The second kind (#2576): the same booking fetched twice from the bank
//! under two ids (for example once over the REST API and once over FinTS),
//! which the fetch could not recognise as one. Both rows are bank rows with
//! the same account, amount, booking date, counterparty and purpose. They
//! merge the same way: the booking keeps one id, the removed row keeps the
//! other as its tombstone, so neither id brings the booking back on a fetch.

use rusqlite::{Connection, OptionalExtension, params};

use super::Vault;
use crate::booking_category::{Assignment, Stamp, Stored, write_category};
use crate::booking_edits::{EditStamp, write_checked, write_note};
use crate::dates::next_version_stamp;
use crate::error::{CoreError, CoreResult};
use crate::i18n::tr;

/// Days between the two booking dates of a pair.
const WINDOW_DAYS: i64 = 3;
/// Setting with the dismissed pairs, one `bank_external_id\tmm_external_id` per line.
const DISMISSED_KEY: &str = "duplicates.dismissed";

/// One side of a possible duplicate.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DuplicateSide {
    pub booking_id: i64,
    pub booking_date: String,
    pub counterparty: String,
    pub purpose: String,
    pub category_name: String,
    /// The category was assigned by hand (or came from MoneyMoney): it wins
    /// over a rule's on merge.
    pub category_by_hand: bool,
    pub note: String,
    pub tags: Vec<String>,
}

/// Where the second entry of a pair comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DuplicateKind {
    /// `imported` is a MoneyMoney row not yet taken over by the bank.
    MoneyMoney,
    /// `imported` is a second bank row of the same booking (#2576).
    Bank,
}

/// A bank booking and a second entry that may be the same booking: an
/// imported MoneyMoney row, or the same booking fetched again under another
/// id ([`DuplicateKind`]).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PossibleDuplicate {
    pub account_id: i64,
    pub account_name: String,
    /// The account's currency (ISO code), for formatting `amount_cents`.
    pub currency: String,
    pub amount_cents: i64,
    pub kind: DuplicateKind,
    /// The row that is removed when `keep_bank` is chosen: the bank row (for
    /// [`DuplicateKind::Bank`] the one without splits, documents or loan links).
    pub bank: DuplicateSide,
    /// The row that lives on under the bank's id.
    pub imported: DuplicateSide,
}

/// Bank rows with what a merge could not carry over (splits, documents, loan
/// links) are left out: merging would lose them. Tags carry over.
macro_rules! pair_columns {
    () => {
        "
    SELECT a.id, a.name, a.currency, b.amount_cents,
           b.id, b.booking_date, b.counterparty, b.purpose, IFNULL(bc.name, ''),
           b.category_id IS NOT NULL AND b.category_source = 'manual', b.note,
           (SELECT group_concat(name, char(31)) FROM (SELECT DISTINCT g.name FROM transaction_tags x
              JOIN tags g ON g.id = x.tag_id AND g.deleted_ms IS NULL WHERE x.transaction_id = b.id)),
           b.external_id,
           m.id, m.booking_date, m.counterparty, m.purpose, IFNULL(mc.name, ''),
           m.category_id IS NOT NULL AND m.category_source = 'manual', m.note,
           (SELECT group_concat(name, char(31)) FROM (SELECT DISTINCT g.name FROM transaction_tags x
              JOIN tags g ON g.id = x.tag_id AND g.deleted_ms IS NULL WHERE x.transaction_id = m.id)),
           m.external_id
      FROM transactions b
      JOIN accounts a ON a.id = b.account_id AND a.deleted_ms IS NULL"
    };
}

/// What the removed row (`b`) must not have: a merge would lose it.
macro_rules! bank_side_filter {
    () => {
        "
      LEFT JOIN categories bc ON bc.id = b.category_id
      LEFT JOIN categories mc ON mc.id = m.category_id
     WHERE b.deleted_ms IS NULL
       AND b.external_id NOT LIKE 'mm-%'
       -- a row that came from MoneyMoney and was taken over by the bank already
       -- carries its import key: it is the result of a match, not a candidate
       AND b.import_fp = ''
       -- not booked yet, as `PENDING_SQL` (a reservation is replaced by the booking)
       AND b.external_id NOT LIKE 'pending-%'
       AND b.external_id NOT LIKE 'advanzia-hold-%'
       AND NOT EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = b.id)
       AND NOT EXISTS (SELECT 1 FROM booking_documents d WHERE d.booking_id = b.id)
       AND NOT EXISTS (SELECT 1 FROM loan_links l WHERE l.transaction_id = b.id)"
    };
}

const PAIRS_SQL: &str = concat!(
    pair_columns!(),
    "
      JOIN transactions m ON m.account_id = b.account_id
                         AND m.amount_cents = b.amount_cents
                         AND m.id != b.id
                         AND m.deleted_ms IS NULL
                         AND m.external_id LIKE 'mm-%'
                         AND m.external_id NOT LIKE 'mm-switch-pending-%'
                         -- a range on the date, not abs(julianday(…)): the
                         -- (account, amount, date) lookup can use the index
                         AND m.booking_date BETWEEN date(b.booking_date, '-' || ?1 || ' days')
                                                AND date(b.booking_date, '+' || ?1 || ' days')",
    bank_side_filter!(),
    "
     ORDER BY b.booking_date DESC, b.id, abs(julianday(m.booking_date) - julianday(b.booking_date)), m.id"
);

/// The same booking fetched twice under two bank ids (#2576): same day, amount,
/// counterparty and purpose (a card payment's purpose carries its reference).
/// Each pair is listed once: the row without splits, documents or loan links is
/// the one removed (`b`); with neither having any, the older row is.
const BANK_TWINS_SQL: &str = concat!(
    pair_columns!(),
    "
      JOIN transactions m ON m.account_id = b.account_id
                         AND m.amount_cents = b.amount_cents
                         AND m.booking_date = b.booking_date
                         AND m.id != b.id
                         AND m.deleted_ms IS NULL
                         AND m.external_id NOT LIKE 'mm-%'
                         AND m.external_id NOT LIKE 'pending-%'
                         AND m.external_id NOT LIKE 'advanzia-hold-%'
                         AND m.counterparty = b.counterparty
                         AND trim(m.purpose) = trim(b.purpose)
                         AND trim(b.purpose) != ''
                         AND (m.id > b.id
                              OR EXISTS (SELECT 1 FROM transaction_splits s WHERE s.transaction_id = m.id)
                              OR EXISTS (SELECT 1 FROM booking_documents d WHERE d.booking_id = m.id)
                              OR EXISTS (SELECT 1 FROM loan_links l WHERE l.transaction_id = m.id))",
    bank_side_filter!(),
    "
     ORDER BY b.booking_date DESC, b.id, m.id"
);

fn dismissed(conn: &Connection) -> CoreResult<Vec<String>> {
    Ok(Vault::setting_inner(conn, DISMISSED_KEY)?
        .map(|v| v.lines().map(str::to_string).collect())
        .unwrap_or_default())
}

/// Bank ids are unique only per account (`UNIQUE (account_id, external_id)`),
/// so the key names the account too.
fn pair_key(account_id: i64, bank_ext: &str, mm_ext: &str) -> String {
    format!("{account_id}\t{bank_ext}\t{mm_ext}")
}

/// The key the first version stored, without the account – still honoured.
fn legacy_pair_key(bank_ext: &str, mm_ext: &str) -> String {
    format!("{bank_ext}\t{mm_ext}")
}

fn possible_duplicates(conn: &Connection) -> CoreResult<Vec<PossibleDuplicate>> {
    let dismissed = dismissed(conn)?;
    let mut out = pairs(
        conn,
        PAIRS_SQL,
        Some(WINDOW_DAYS),
        DuplicateKind::MoneyMoney,
        &dismissed,
    )?;
    out.extend(pairs(
        conn,
        BANK_TWINS_SQL,
        None,
        DuplicateKind::Bank,
        &dismissed,
    )?);
    // newest first across both kinds (stable: each query's order stays)
    out.sort_by(|a, b| b.bank.booking_date.cmp(&a.bank.booking_date));
    Ok(out)
}

fn pairs(
    conn: &Connection,
    sql: &str,
    window_days: Option<i64>,
    kind: DuplicateKind,
    dismissed: &[String],
) -> CoreResult<Vec<PossibleDuplicate>> {
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map(rusqlite::params_from_iter(window_days), |r| {
        let side = |o: usize| -> rusqlite::Result<DuplicateSide> {
            Ok(DuplicateSide {
                booking_id: r.get(o)?,
                booking_date: r.get(o + 1)?,
                counterparty: r.get(o + 2)?,
                purpose: r.get(o + 3)?,
                category_name: r.get(o + 4)?,
                category_by_hand: r.get(o + 5)?,
                note: r.get(o + 6)?,
                tags: r
                    .get::<_, Option<String>>(o + 7)?
                    .map(|t| t.split('\u{1f}').map(str::to_string).collect())
                    .unwrap_or_default(),
            })
        };
        let pair = PossibleDuplicate {
            account_id: r.get(0)?,
            account_name: r.get(1)?,
            currency: r.get(2)?,
            amount_cents: r.get(3)?,
            kind,
            bank: side(4)?,
            imported: side(13)?,
        };
        let (bank_ext, mm_ext): (String, String) = (r.get(12)?, r.get(21)?);
        let mut keys = vec![
            pair_key(pair.account_id, &bank_ext, &mm_ext),
            legacy_pair_key(&bank_ext, &mm_ext),
        ];
        // Two bank rows have no fixed roles: which one is removed follows their
        // splits, documents and loan links, which may change after "Kein Duplikat".
        if kind == DuplicateKind::Bank {
            keys.push(pair_key(pair.account_id, &mm_ext, &bank_ext));
        }
        Ok((pair, keys))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (pair, keys) = row?;
        if !keys.iter().any(|k| dismissed.contains(k)) {
            out.push(pair);
        }
    }
    Ok(out)
}

/// Merges one pair. The booking lives on in the imported row's place under
/// the bank's external id (the next fetch reports it by that id); the bank
/// row is removed. `keep_bank` decides the texts. Nothing the user entered is
/// lost: a category assigned by hand beats one from a rule, whichever side it
/// is on (a tie goes to the kept side); two different notes are joined; tags
/// of both stay. Without a category the rules run. Checks again that the two
/// still form a pair: the list may be stale.
fn merge(conn: &Connection, bank_id: i64, imported_id: i64, keep_bank: bool) -> CoreResult<()> {
    let Some(kind) = possible_duplicates(conn)?
        .iter()
        .find(|p| p.bank.booking_id == bank_id && p.imported.booking_id == imported_id)
        .map(|p| p.kind)
    else {
        return Err(CoreError::invalid(tr(
            "Die beiden Buchungen lassen sich nicht (mehr) zusammenführen.",
        )));
    };
    struct Side {
        ext: String,
        category: Stored,
        note: String,
        note_ms: i64,
        checked: i64,
        checked_ms: i64,
        tags_ms: i64,
    }
    impl Side {
        /// manual (by hand or from MoneyMoney) > rule > none
        fn rank(&self) -> u8 {
            match self.category.assignment {
                Assignment::None => 0,
                Assignment::Rule { .. } => 1,
                Assignment::Manual(_) => 2,
            }
        }
    }
    let read = |id: i64| -> CoreResult<Side> {
        let category = Stored::read(conn, id)?;
        Ok(conn.query_row(
            "SELECT external_id, note, note_ms, checked, checked_ms, tags_ms FROM transactions WHERE id = ?1",
            [id],
            |r| {
                Ok(Side {
                    ext: r.get(0)?,
                    category,
                    note: r.get(1)?,
                    note_ms: r.get(2)?,
                    checked: r.get(3)?,
                    checked_ms: r.get(4)?,
                    tags_ms: r.get(5)?,
                })
            },
        )?)
    };
    let bank = read(bank_id)?;
    let mm = read(imported_id)?;
    // The id the booking keeps, and the one the removed row keeps as tombstone.
    // With MoneyMoney, the bank's (the next fetch reports it). With two bank ids
    // the smaller one, whichever row lives on: which row that is follows its
    // splits, documents and loan links, and may differ between devices. Two
    // devices merging the same pair before they sync must keep the same id, or
    // each would delete the booking under the other's id.
    let (live_ext, tomb_ext) = match kind {
        DuplicateKind::Bank if mm.ext < bank.ext => (mm.ext.clone(), bank.ext.clone()),
        _ => (bank.ext.clone(), mm.ext.clone()),
    };
    let (kept, other) = if keep_bank {
        (&bank, &mm)
    } else {
        (&mm, &bank)
    };
    let cat_from = if other.rank() > kept.rank() {
        other
    } else {
        kept
    };
    let note = match (kept.note.trim(), other.note.trim()) {
        (k, o) if o.is_empty() || k == o => k.to_string(),
        ("", o) => o.to_string(),
        (k, o) => format!("{k} · {o}"),
    };
    let tx = conn.unchecked_transaction()?;
    // (account, external_id) is unique: the bank row's id moves aside first
    tx.execute(
        "UPDATE transactions SET external_id = external_id || '#merged-' || id WHERE id = ?1",
        [bank_id],
    )?;
    // Each text field: the kept entry's when it has one, else the other's
    // (the bank's wording is what the next fetch reports, MoneyMoney's may be
    // a raw format like "Akto:… ABZR: …"). The salary override likewise.
    let pick = |f: &str| {
        format!(
            "{f} = CASE WHEN ?4 THEN (CASE WHEN b.{f} != '' THEN b.{f} ELSE transactions.{f} END)
                        ELSE (CASE WHEN transactions.{f} != '' THEN transactions.{f} ELSE b.{f} END) END"
        )
    };
    tx.execute(
        &format!(
            "UPDATE transactions SET external_id = ?2, {}, {}, {}, {},
                    salary_flag = CASE WHEN ?4 THEN COALESCE(b.salary_flag, transactions.salary_flag)
                                       ELSE COALESCE(transactions.salary_flag, b.salary_flag) END
               FROM (SELECT counterparty, purpose, counterparty_iban, booking_text, salary_flag
                       FROM transactions WHERE id = ?3) AS b
              WHERE transactions.id = ?1",
            pick("counterparty"),
            pick("purpose"),
            pick("counterparty_iban"),
            pick("booking_text"),
        ),
        params![imported_id, live_ext, bank_id, keep_bank],
    )?;
    // tags of both: the kept booking gets the union (a split one on every part, #2773)
    crate::tags::copy_tags(&tx, bank_id, imported_id)?;
    crate::tags::parts_follow_booking(&tx, imported_id)?;
    // Tags nobody has touched on either side stay open to rule tags
    // (`tag_by_rules` only tags `tags_ms = 0`): their stamp follows the rules.
    let rule_tags = bank.tags_ms == 0
        && mm.tags_ms == 0
        && !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM hidden_part_tags
                            WHERE transaction_id IN (?1, ?2) AND tags_ms > 0 AND part_uuid NOT GLOB ?3)",
            params![bank_id, imported_id, crate::tags::merge::FOLDED_PATTERN],
            |r| r.get::<_, bool>(0),
        )?;
    // Every merged field gets the merge time as its stamp, also where the value
    // stayed the imported one: sync keeps the newer stamp per field, and a
    // device still holding the bank row must not win back its own value.
    // A category, note or check mark that neither row has and nobody cleared
    // keeps its stamp: a time there would mean the user cleared it.
    let untouched = matches!(cat_from.category.assignment, Assignment::None)
        && !bank.category.cleared_by_hand()
        && !mm.category.cleared_by_hand();
    let latest = bank.category.ms.max(mm.category.ms);
    let category_ms = if untouched {
        latest
    } else {
        next_version_stamp(latest)
    };
    write_category(
        &tx,
        imported_id,
        cat_from.category.assignment,
        Stamp::Exactly(category_ms),
    )?;
    let checked = mm.checked != 0 || bank.checked != 0;
    let (note_ms, checked_ms) = (
        bank.note_ms.max(mm.note_ms),
        bank.checked_ms.max(mm.checked_ms),
    );
    let note_ms = if note.is_empty() && note_ms == 0 {
        0
    } else {
        next_version_stamp(note_ms)
    };
    let checked_ms = if !checked && checked_ms == 0 {
        0
    } else {
        next_version_stamp(checked_ms)
    };
    write_note(&tx, imported_id, &note, EditStamp::Exactly(note_ms))?;
    write_checked(&tx, imported_id, checked, EditStamp::Exactly(checked_ms))?;
    tx.execute(
        "UPDATE transactions
            SET (text_ms, tags_ms) =
                    (SELECT next_version_stamp(MAX(b.text_ms, transactions.text_ms)),
                            CASE WHEN ?2 THEN 0 ELSE next_version_stamp(MAX(b.tags_ms, transactions.tags_ms,
                                COALESCE((SELECT MAX(h.tags_ms) FROM hidden_part_tags h
                                           WHERE h.transaction_id IN (?1, ?3)), 0))) END
                       FROM transactions b WHERE b.id = ?3)
          WHERE id = ?1",
        params![imported_id, rule_tags, bank_id],
    )?;
    // the removed copy keeps the imported row's old id as a tombstone, so
    // another device still holding that row drops it on merge
    tx.execute(
        "UPDATE transactions SET external_id = ?2 WHERE id = ?1",
        params![bank_id, tomb_ext],
    )?;
    // linked receipts (#590) of the removed copy go to the one that stays
    crate::document_links::hand_over(&tx, bank_id, imported_id)?;
    crate::sync_merge::soft_delete_booking(&tx, bank_id)?;
    // still without a category: the rules may know the kept text
    Vault::apply_rules_to(&tx, &std::collections::HashSet::from([imported_id]))?;
    // the merge stamp for the tags too, unless the rules stamped them already; in any case later
    // than what either booking only remembers (#3974)
    tx.execute(
        "UPDATE transactions SET tags_ms = next_version_stamp(h.ms)
           FROM (SELECT COALESCE(MAX(tags_ms), 0) AS ms FROM hidden_part_tags
                  WHERE transaction_id IN (?1, ?2)) AS h
          WHERE transactions.id = ?1 AND transactions.tags_ms <= h.ms",
        [imported_id, bank_id],
    )?;
    tx.commit()?;
    Ok(())
}

#[uniffi::export]
impl Vault {
    /// Pairs of a bank booking and an imported MoneyMoney row that may be the
    /// same booking (same account and amount, at most three days apart), and
    /// pairs of two bank rows of the same booking fetched under two ids (same
    /// day, amount, counterparty and purpose; [`DuplicateKind::Bank`]),
    /// newest first. Dismissed pairs are left out. A booking can appear in
    /// several pairs; merging one removes the others it was part of.
    pub fn possible_duplicates(&self) -> Result<Vec<PossibleDuplicate>, CoreError> {
        possible_duplicates(&*self.db()?)
    }

    /// Merges a pair from [`Vault::possible_duplicates`] into one booking
    /// under the bank's id. `keep_bank`: it keeps the bank entry's texts,
    /// category and note, else the imported entry's; the other fills in what
    /// is missing. For a [`DuplicateKind::Bank`] pair the removed row keeps
    /// the second id as its tombstone.
    pub fn merge_possible_duplicate(
        &self,
        bank_booking_id: i64,
        imported_booking_id: i64,
        keep_bank: bool,
    ) -> Result<(), CoreError> {
        merge(
            &*self.db()?,
            bank_booking_id,
            imported_booking_id,
            keep_bank,
        )
    }

    /// "Kein Duplikat": the pair is no longer offered.
    pub fn dismiss_possible_duplicate(
        &self,
        bank_booking_id: i64,
        imported_booking_id: i64,
    ) -> Result<(), CoreError> {
        let db = self.db()?;
        let ext = |id: i64| -> CoreResult<Option<(i64, String)>> {
            Ok(db
                .query_row(
                    "SELECT account_id, external_id FROM transactions WHERE id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?)
        };
        let (Some((account, b)), Some((_, m))) = (ext(bank_booking_id)?, ext(imported_booking_id)?)
        else {
            return Ok(());
        };
        let mut list = dismissed(&db)?;
        let key = pair_key(account, &b, &m);
        if !list.contains(&key) {
            list.push(key);
            Vault::set_setting_inner(&db, DISMISSED_KEY, &list.join("\n"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
