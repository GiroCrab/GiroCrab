//! Planned payments (#240): everything that is already ordered at the bank
//! but not booked yet. Today that are scheduled transfers (HKCSE); standing
//! orders, direct-debit collections and batch transfers add their own sources
//! to [`Vault::list_planned_payments`]. Only real orders appear here, never
//! guesses from the booking history (`recurring.rs`).

use rusqlite::{Connection, params};

use crate::connectors::TransferJob;
use crate::dates::today_iso as today;
use crate::error::{CoreError, CoreResult};
use crate::schema::{has_column, has_table};
use crate::vault::Vault;

/// Step 17: scheduled transfers sent to the bank. `end_to_end_id` is the merge
/// key. Rows stay until the execution date has passed or a fetched booking
/// settles them ([`drop_booked`], #1881; marked in `settled_ms` since step 43, #1900). Idempotent like the steps before.
pub(crate) fn planned_transfers(conn: &Connection) -> CoreResult<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS planned_transfers (
            id              INTEGER PRIMARY KEY,
            account_id      INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            end_to_end_id   TEXT    NOT NULL UNIQUE,
            execution_date  TEXT    NOT NULL,          -- YYYY-MM-DD
            recipient_name  TEXT    NOT NULL DEFAULT '',
            recipient_iban  TEXT    NOT NULL DEFAULT '',
            amount_cents    INTEGER NOT NULL,          -- positive = outgoing
            purpose         TEXT    NOT NULL DEFAULT '',
            created_ms      INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS planned_transfers_date
            ON planned_transfers(execution_date);",
    )?;
    Ok(())
}

/// Step 21 (#143): `kind` tells scheduled transfers (`transfer`, outgoing)
/// from submitted direct debit collections (`debit`, incoming); amounts stay
/// positive. Idempotent.
pub(crate) fn planned_kind(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "planned_transfers", "kind")? {
        conn.execute_batch(
            "ALTER TABLE planned_transfers ADD COLUMN kind TEXT NOT NULL DEFAULT 'transfer';",
        )?;
    }
    Ok(())
}

/// Step 43 (#1900): `settled_ms` marks a scheduled order the bank's booking has
/// settled (NULL = still open), so a vault merge cannot bring it back. The date
/// index already covers it for the `settled_ms IS NULL` filter that lists and
/// counts get in part 2; no query reads it yet. Idempotent.
pub(crate) fn planned_settled(conn: &Connection) -> CoreResult<()> {
    if !has_column(conn, "main", "planned_transfers", "settled_ms")? {
        conn.execute_batch("ALTER TABLE planned_transfers ADD COLUMN settled_ms INTEGER;")?;
    }
    conn.execute_batch(
        "DROP INDEX IF EXISTS planned_transfers_date;
         CREATE INDEX IF NOT EXISTS planned_transfers_date_settled
            ON planned_transfers(execution_date, settled_ms);",
    )?;
    Ok(())
}

/// Step 74: what the bank reports for a scheduled transfer (HKCSB): its order id and whether it
/// may be changed or deleted. Rows recorded by this app at submission start without them and
/// get them from the next fetch ([`reconcile_scheduled`]). Idempotent.
pub(crate) fn planned_bank_order(conn: &Connection) -> CoreResult<()> {
    for (column, definition) in [
        ("bank_order_id", "TEXT NOT NULL DEFAULT ''"),
        ("can_change", "INTEGER NOT NULL DEFAULT 0"),
        ("can_delete", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        if !has_column(conn, "main", "planned_transfers", column)? {
            conn.execute_batch(&format!(
                "ALTER TABLE planned_transfers ADD COLUMN {column} {definition};"
            ))?;
        }
    }
    Ok(())
}

/// What kind of order a planned payment comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PlannedKind {
    /// Scheduled transfer (Terminüberweisung, HKCSE).
    ScheduledTransfer,
    /// Standing order (Dauerauftrag, #239), read from the bank.
    StandingOrder,
    /// Direct debit collection handed to the bank (#143), incoming.
    DirectDebit,
}

/// One future payment with an order at the bank.
#[derive(Debug, Clone, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlannedPayment {
    /// Stable across reloads, e.g. `transfer-12`.
    pub id: String,
    pub kind: PlannedKind,
    pub account_id: i64,
    pub account_name: String,
    /// Execution date `YYYY-MM-DD`.
    pub date: String,
    pub counterparty: String,
    pub counterparty_iban: String,
    /// Negative = outgoing, like bookings.
    pub amount_cents: i64,
    pub purpose: String,
    /// Standing orders: `M` (months) or `W` (weeks), else "".
    pub rhythm_unit: String,
    /// Standing orders: every n-th month/week, else 0.
    pub rhythm_interval: u32,
}

/// A scheduled transfer the bank numbered, the handle for changing or deleting it
/// ([`crate::models::ScheduledTransferRequest::order_row_id`]).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ScheduledTransferInfo {
    /// `planned_transfers.id`; the planned payment of it has the id `transfer-<id>`.
    pub id: i64,
    pub account_id: i64,
    /// The bank's order id.
    pub order_id: String,
    pub recipient_name: String,
    pub recipient_iban: String,
    /// Positive = outgoing.
    pub amount_cents: i64,
    pub purpose: String,
    /// `YYYY-MM-DD`.
    pub execution_date: String,
    pub can_change: bool,
    pub can_delete: bool,
}

/// Sums of the planned payments in a period (SQL aggregate, no row loading).
#[derive(Debug, Clone, Default, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlannedTotals {
    pub count: u32,
    /// Sum of the outgoing payments (negative or 0).
    pub outgoing_cents: i64,
    /// Sum of the incoming payments (positive or 0).
    pub incoming_cents: i64,
}

/// Rows whose date is long past never show again (the list starts at today);
/// dropped on every insert so the table cannot grow without bound.
fn prune_old(db: &Connection) -> CoreResult<()> {
    db.execute(
        "DELETE FROM planned_transfers WHERE execution_date < date('now', '-400 days')",
        [],
    )?;
    Ok(())
}

/// Start of an `end_to_end_id` made up here for an order the bank reported without a usable
/// one. It is no reference of the payment and never sent to the bank.
const MADE_UP: &str = "bank-";

pub(crate) fn is_made_up(end_to_end_id: &str) -> bool {
    end_to_end_id.starts_with(MADE_UP)
}

/// Start of a made-up key that keeps the order's reference: `bank-ref-2:MIETE`.
const TAKEN_REFERENCE: &str = "bank-ref-";

/// The payment's own reference in a stored `end_to_end_id`, empty when the key is made up
/// without one.
fn own_reference(key: &str) -> &str {
    match key.strip_prefix(TAKEN_REFERENCE) {
        Some(rest) => rest.split_once(':').map_or("", |(_, reference)| reference),
        None if is_made_up(key) => "",
        None => key,
    }
}

/// `key`, or `key#2`, `key#3` … when another order has it: the column is unique in the whole
/// vault, the bank's order ids are not (#3660).
fn free_key(conn: &Connection, key: &str) -> CoreResult<String> {
    let mut candidate = key.to_string();
    let mut n = 1;
    while has_key(conn, &candidate)? {
        n += 1;
        candidate = format!("{key}#{n}");
    }
    Ok(candidate)
}

fn has_key(conn: &Connection, key: &str) -> CoreResult<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM planned_transfers WHERE end_to_end_id = ?1)",
        [key],
        |r| r.get(0),
    )?)
}

/// The `end_to_end_id` a new row gets: the order's own reference, or a made-up key when it has
/// none. A reference may be used for several orders ("MIETE"): the first one has it, the key of
/// the others keeps it. So does the key of one that looks made up.
fn new_key(
    conn: &Connection,
    reference: &str,
    order_id: &str,
    date: &str,
    iban: &str,
    cents: i64,
) -> CoreResult<String> {
    if !reference.is_empty() {
        let mut key = reference.to_string();
        let mut n = 1;
        while is_made_up(reference) && n == 1 || has_key(conn, &key)? {
            n += 1;
            key = format!("{TAKEN_REFERENCE}{n}:{reference}");
        }
        return Ok(key);
    }
    if order_id.is_empty() {
        free_key(conn, &format!("{MADE_UP}{date}-{iban}-{cents}"))
    } else {
        free_key(conn, &format!("{MADE_UP}{order_id}"))
    }
}

/// What decides whether a stored row is the order the bank or another vault reports.
struct StoredOrder {
    id: i64,
    account_id: i64,
    kind: String,
    key: String,
    number: String,
    date: String,
    iban: String,
    cents: i64,
    created_ms: i64,
    open: bool,
}

impl StoredOrder {
    fn has_reference(&self, reference: &str) -> bool {
        !reference.is_empty() && own_reference(&self.key) == reference
    }

    fn holds(&self, date: &str, iban: &str, cents: i64) -> bool {
        self.date == date && self.iban == iban && self.cents == cents
    }
}

/// Every stored order, open ones first.
fn stored_orders(conn: &Connection) -> CoreResult<Vec<StoredOrder>> {
    let mut q = conn.prepare(
        "SELECT id, account_id, kind, end_to_end_id, bank_order_id, execution_date,
                recipient_iban, amount_cents, created_ms, settled_ms IS NULL
         FROM planned_transfers ORDER BY settled_ms IS NOT NULL, id",
    )?;
    Ok(q.query_map([], |r| {
        Ok(StoredOrder {
            id: r.get(0)?,
            account_id: r.get(1)?,
            kind: r.get(2)?,
            key: r.get(3)?,
            number: r.get(4)?,
            date: r.get(5)?,
            iban: r.get(6)?,
            cents: r.get(7)?,
            created_ms: r.get(8)?,
            open: r.get(9)?,
        })
    })?
    .collect::<Result<_, _>>()?)
}

impl Vault {
    /// Remembers a scheduled transfer the bank accepted.
    pub(crate) fn record_planned_transfer(
        &self,
        account_id: i64,
        job: &TransferJob,
    ) -> CoreResult<()> {
        let Some(date) = job.execution_date.as_deref() else {
            return Ok(());
        };
        let db = self.db()?;
        prune_old(&db)?;
        db.execute(
            "INSERT OR IGNORE INTO planned_transfers(account_id, end_to_end_id, execution_date,
                    recipient_name, recipient_iban, amount_cents, purpose, created_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                account_id,
                job.end_to_end_id,
                date,
                job.recipient_name,
                job.recipient_iban,
                job.amount_cents,
                job.purpose,
                crate::dates::now_ms()
            ],
        )?;
        Ok(())
    }
}

impl Vault {
    /// One open, numbered scheduled transfer by its row id, with its EndToEndId.
    pub(crate) fn scheduled_transfer(
        &self,
        row_id: i64,
    ) -> CoreResult<Option<(ScheduledTransferInfo, String)>> {
        let db = self.db()?;
        let mut q = db.prepare(&format!(
            "SELECT {SCHEDULED_COLUMNS} FROM planned_transfers p
             JOIN accounts a ON a.id = p.account_id
             WHERE p.id = ?1 AND a.deleted_ms IS NULL AND p.kind = 'transfer'
               AND p.settled_ms IS NULL"
        ))?;
        let mut rows = q.query_map([row_id], scheduled_from)?;
        Ok(rows.next().transpose()?)
    }

    /// After the bank accepted a change or deletion: mirror it until the next fetch. A change
    /// gives the order a new number at the bank: the row takes it, or loses its own until the
    /// fetch matches it again when the bank did not say; a deleted order leaves the list like a settled one.
    pub(crate) fn record_scheduled_order(
        &self,
        account_id: i64,
        job: &crate::connectors::ScheduledTransferJob,
        new_order_id: Option<&str>,
    ) -> CoreResult<()> {
        use crate::models::ScheduledTransferAction as Action;
        let db = self.db()?;
        match job.action {
            Action::Delete => {
                db.execute(
                    "UPDATE planned_transfers SET settled_ms = ?3 WHERE id = ?1 AND account_id = ?2",
                    params![job.row_id, account_id, crate::dates::now_ms()],
                )?;
            }
            Action::Change => {
                db.execute(
                    "UPDATE planned_transfers SET execution_date = ?3, recipient_name = ?4,
                            recipient_iban = ?5, amount_cents = ?6, purpose = ?7, bank_order_id = ?8
                     WHERE id = ?1 AND account_id = ?2 AND settled_ms IS NULL",
                    params![
                        job.row_id,
                        account_id,
                        job.execution_date,
                        job.recipient_name,
                        job.recipient_iban,
                        job.amount_cents,
                        job.purpose,
                        new_order_id.unwrap_or_default()
                    ],
                )?;
            }
        }
        Ok(())
    }
}

impl Vault {
    /// Remembers a collection the bank accepted (incoming on `date`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn insert_planned_debit(
        db: &Connection,
        account_id: i64,
        end_to_end_id: &str,
        date: &str,
        debtor_name: &str,
        debtor_iban: &str,
        amount_cents: i64,
        purpose: &str,
    ) -> CoreResult<()> {
        prune_old(db)?;
        db.execute(
            "INSERT OR IGNORE INTO planned_transfers(account_id, end_to_end_id, execution_date,
                    recipient_name, recipient_iban, amount_cents, purpose, created_ms, kind)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'debit')",
            params![
                account_id,
                end_to_end_id,
                date,
                debtor_name,
                debtor_iban,
                amount_cents,
                purpose,
                crate::dates::now_ms()
            ],
        )?;
        Ok(())
    }
}

/// Matches the scheduled transfers the bank reported for `account_id` (a complete HKCSB fetch)
/// with the stored ones, so that orders placed elsewhere (another device, the bank's own app)
/// show up here too and later changes there are followed:
/// 1. a stored row with the same bank order id, else
/// 2. one with the same EndToEndId (the bank echoes the one this app sent), date, IBAN and
///    amount, else
/// 3. for an order without a reference: one the bank has not numbered with the same date, IBAN
///    and amount, else
/// 4. for one with a reference: an open one with the reference alone (changed at the bank), or
///    as in 3.
///
/// Each step runs for all orders before the next one: the list has no fixed order, and a
/// reference may be used for several orders ("MIETE").
///
/// Anything unmatched is inserted. An order without a number that is stored as settled stays so:
/// the bank still lists one that is booked by now. A row the bank numbered earlier but does not list any more
/// was deleted or executed: it is marked settled (like a booked one, so a vault merge cannot
/// bring it back). Rows without a bank order id are never removed here; the booking match does that.
/// Returns the stored rows of the orders in the list: the bank confirmed them as open.
pub(crate) fn reconcile_scheduled(
    conn: &Connection,
    account_id: i64,
    orders: &[&crate::connectors::RemoteScheduledTransfer],
) -> CoreResult<Vec<i64>> {
    match_scheduled(conn, account_id, orders, true)
}

/// Like [`reconcile_scheduled`] for a list the bank did not deliver completely (#3660): the orders
/// read are added or updated, none is settled for missing from it.
pub(crate) fn update_scheduled(
    conn: &Connection,
    account_id: i64,
    orders: &[&crate::connectors::RemoteScheduledTransfer],
) -> CoreResult<Vec<i64>> {
    match_scheduled(conn, account_id, orders, false)
}

fn match_scheduled(
    conn: &Connection,
    account_id: i64,
    orders: &[&crate::connectors::RemoteScheduledTransfer],
    complete: bool,
) -> CoreResult<Vec<i64>> {
    prune_old(conn)?;
    let mut claimed: Vec<i64> = Vec::new();
    // two pages of the list may overlap
    let mut numbers = std::collections::HashSet::new();
    let orders: Vec<_> = orders
        .iter()
        .filter(|o| o.order_id.is_empty() || numbers.insert(o.order_id.as_str()))
        .collect();
    let mut stored = stored_orders(conn)?;
    stored.retain(|r| r.account_id == account_id && r.kind == "transfer");
    let mut rows: Vec<Option<i64>> = vec![None; orders.len()];
    for pass in 0..4 {
        for (o, row) in orders.iter().zip(&mut rows) {
            if row.is_some() {
                continue;
            }
            let first = |fits: &dyn Fn(&StoredOrder) -> bool| {
                let free = |r: &&StoredOrder| !claimed.contains(&r.id) && fits(r);
                stored.iter().find(free).map(|r| r.id)
            };
            let has_reference = !o.end_to_end_id.is_empty();
            let same =
                |r: &StoredOrder| r.holds(&o.execution_date, &o.recipient_iban, o.amount_cents);
            let by_reference = |r: &StoredOrder| r.has_reference(&o.end_to_end_id);
            let unnumbered = |r: &StoredOrder| r.open && r.number.is_empty() && same(r);
            // a settled one too: the bank may still list an order that is booked by now
            let from_list = |r: &StoredOrder| {
                r.number.is_empty()
                    && is_made_up(&r.key)
                    && own_reference(&r.key).is_empty()
                    && same(r)
                    && (r.open || o.order_id.is_empty())
            };
            *row = match pass {
                0 => first(&|r| !o.order_id.is_empty() && r.number == o.order_id),
                1 => first(&|r| {
                    by_reference(r) && same(r) && (r.number.is_empty() || o.order_id.is_empty())
                }),
                2 if !has_reference => first(&unnumbered).or_else(|| first(&from_list)),
                3 if has_reference => first(&|r| r.open && by_reference(r))
                    .or_else(|| first(&unnumbered))
                    .or_else(|| first(&from_list)),
                _ => None,
            };
            claimed.extend(*row);
        }
    }
    for (o, row) in orders.into_iter().zip(rows) {
        match row {
            Some(id) => {
                // a row the booking match settled stays settled
                conn.execute(
                    "UPDATE planned_transfers SET bank_order_id = ?2, execution_date = ?3,
                            recipient_name = ?4, recipient_iban = ?5, amount_cents = ?6,
                            purpose = ?7, can_change = ?8, can_delete = ?9
                     WHERE id = ?1 AND settled_ms IS NULL",
                    params![
                        id,
                        o.order_id,
                        o.execution_date,
                        o.recipient_name,
                        o.recipient_iban,
                        o.amount_cents,
                        o.purpose,
                        o.can_change,
                        o.can_delete
                    ],
                )?;
            }
            None => {
                let e2e = new_key(
                    conn,
                    &o.end_to_end_id,
                    &o.order_id,
                    &o.execution_date,
                    &o.recipient_iban,
                    o.amount_cents,
                )?;
                conn.execute(
                    "INSERT INTO planned_transfers(account_id, end_to_end_id,
                            execution_date, recipient_name, recipient_iban, amount_cents, purpose,
                            created_ms, kind, bank_order_id, can_change, can_delete)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'transfer', ?9, ?10, ?11)",
                    params![
                        account_id,
                        e2e,
                        o.execution_date,
                        o.recipient_name,
                        o.recipient_iban,
                        o.amount_cents,
                        o.purpose,
                        crate::dates::now_ms(),
                        o.order_id,
                        o.can_change,
                        o.can_delete
                    ],
                )?;
                claimed.push(conn.last_insert_rowid());
            }
        }
    }
    if !complete {
        return Ok(claimed);
    }
    let mut q = conn.prepare(
        "SELECT id FROM planned_transfers
         WHERE account_id = ?1 AND kind = 'transfer' AND settled_ms IS NULL AND bank_order_id <> ''",
    )?;
    let numbered = q
        .query_map([account_id], |r| r.get::<_, i64>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for id in numbered.into_iter().filter(|id| !claimed.contains(id)) {
        conn.execute(
            "UPDATE planned_transfers SET settled_ms = ?2 WHERE id = ?1",
            params![id, crate::dates::now_ms()],
        )?;
    }
    Ok(claimed)
}

fn check_date(label: &str, d: &str) -> CoreResult<()> {
    jiff::civil::Date::strptime("%Y-%m-%d", d)
        .map(|_| ())
        .map_err(|_| CoreError::invalid(format!("{label}: {d}")))
}

const SCHEDULED_COLUMNS: &str = "p.id, p.account_id, p.bank_order_id, p.recipient_name,
    p.recipient_iban, p.amount_cents, p.purpose, p.execution_date, p.can_change, p.can_delete,
    p.end_to_end_id";

fn scheduled_from(r: &rusqlite::Row) -> rusqlite::Result<(ScheduledTransferInfo, String)> {
    Ok((
        ScheduledTransferInfo {
            id: r.get(0)?,
            account_id: r.get(1)?,
            order_id: r.get(2)?,
            recipient_name: r.get(3)?,
            recipient_iban: r.get(4)?,
            amount_cents: r.get(5)?,
            purpose: r.get(6)?,
            execution_date: r.get(7)?,
            can_change: r.get(8)?,
            can_delete: r.get(9)?,
        },
        r.get(10)?,
    ))
}

#[uniffi::export]
impl Vault {
    /// The scheduled transfers the bank numbered (see `reconcile_scheduled`), still open, of the
    /// given accounts (empty = all), by execution date. Only these can be changed or deleted.
    pub fn list_scheduled_transfers(
        &self,
        account_ids: Vec<i64>,
    ) -> Result<Vec<ScheduledTransferInfo>, CoreError> {
        let db = self.db()?;
        let mut q = db.prepare(&format!(
            "SELECT {SCHEDULED_COLUMNS} FROM planned_transfers p
             JOIN accounts a ON a.id = p.account_id
             WHERE a.deleted_ms IS NULL AND p.kind = 'transfer' AND p.settled_ms IS NULL
               AND p.bank_order_id <> '' AND p.execution_date >= ?1
             ORDER BY p.execution_date, p.id"
        ))?;
        let rows = q.query_map([today()], scheduled_from)?;
        let mut out = Vec::new();
        for o in rows {
            let (o, _) = o?;
            if account_ids.is_empty() || account_ids.contains(&o.account_id) {
                out.push(o);
            }
        }
        Ok(out)
    }

    /// Planned payments with execution date in `[from, to]` (`YYYY-MM-DD`,
    /// `None` = from today / open end), oldest first. `account_ids` empty = all.
    pub fn list_planned_payments(
        &self,
        from: Option<String>,
        to: Option<String>,
        account_ids: Vec<i64>,
    ) -> Result<Vec<PlannedPayment>, CoreError> {
        let from = from.unwrap_or_else(today);
        check_date("from", &from)?;
        if let Some(t) = &to {
            check_date("to", t)?;
        }
        let db = self.db()?;
        let mut q = db.prepare(
            "SELECT p.id, p.account_id, a.name, p.execution_date, p.recipient_name,
                    p.recipient_iban, p.amount_cents, p.purpose, p.kind
             FROM planned_transfers p JOIN accounts a ON a.id = p.account_id
             WHERE a.deleted_ms IS NULL AND p.settled_ms IS NULL AND p.execution_date >= ?1
               AND (?2 IS NULL OR p.execution_date <= ?2)
             ORDER BY p.execution_date, p.id",
        )?;
        let rows = q.query_map(params![from, to], |r| {
            let debit = r.get::<_, String>(8)? == "debit";
            Ok(PlannedPayment {
                id: format!("transfer-{}", r.get::<_, i64>(0)?),
                kind: if debit {
                    PlannedKind::DirectDebit
                } else {
                    PlannedKind::ScheduledTransfer
                },
                account_id: r.get(1)?,
                account_name: r.get(2)?,
                date: r.get(3)?,
                counterparty: r.get(4)?,
                counterparty_iban: r.get(5)?,
                amount_cents: if debit {
                    r.get::<_, i64>(6)?
                } else {
                    -r.get::<_, i64>(6)?
                },
                purpose: r.get(7)?,
                rhythm_unit: String::new(),
                rhythm_interval: 0,
            })
        })?;
        let mut out = Vec::new();
        for p in rows {
            let p = p?;
            if account_ids.is_empty() || account_ids.contains(&p.account_id) {
                out.push(p);
            }
        }
        // Standing orders: the executions in the same period.
        let parse = |s: &str| jiff::civil::Date::strptime("%Y-%m-%d", s).ok();
        if let Some(f) = parse(&from) {
            let t = to.as_deref().and_then(parse);
            out.extend(crate::standing_orders::planned_executions(
                &db,
                f,
                t,
                &account_ids,
            )?);
        }
        out.sort_by(|a, b| (&a.date, &a.id).cmp(&(&b.date, &b.id)));
        Ok(out)
    }

    /// Number of scheduled transfers and direct debits from today on, over all accounts
    /// (sidebar badge): one `COUNT(*)`, no rows are loaded.
    pub fn count_planned_payments(&self) -> Result<u32, CoreError> {
        let db = self.db()?;
        let n: i64 = db.query_row(
            "SELECT count(*) FROM planned_transfers p JOIN accounts a ON a.id = p.account_id
             WHERE a.deleted_ms IS NULL AND p.settled_ms IS NULL AND p.execution_date >= ?1",
            [today()],
            |r| r.get(0),
        )?;
        Ok(u32::try_from(n).unwrap_or(u32::MAX))
    }

    /// Count and sums of what [`Self::list_planned_payments`] would return, as one SQL
    /// aggregate (no rows are loaded or built).
    pub fn planned_payment_totals(
        &self,
        from: Option<String>,
        to: Option<String>,
        account_ids: Vec<i64>,
    ) -> Result<PlannedTotals, CoreError> {
        let from = from.unwrap_or_else(today);
        check_date("from", &from)?;
        if let Some(t) = &to {
            check_date("to", t)?;
        }
        // Integer ids only: safe to inline.
        let filter = if account_ids.is_empty() {
            String::new()
        } else {
            let ids: Vec<String> = account_ids.iter().map(i64::to_string).collect();
            format!(" AND p.account_id IN ({})", ids.join(","))
        };
        let sql = format!(
            "SELECT count(*),
                    coalesce(sum(CASE WHEN p.kind = 'debit' THEN 0 ELSE p.amount_cents END), 0),
                    coalesce(sum(CASE WHEN p.kind = 'debit' THEN p.amount_cents ELSE 0 END), 0)
             FROM planned_transfers p JOIN accounts a ON a.id = p.account_id
             WHERE a.deleted_ms IS NULL AND p.settled_ms IS NULL AND p.execution_date >= ?1
               AND (?2 IS NULL OR p.execution_date <= ?2){filter}"
        );
        let db = self.db()?;
        let (count, out, inc): (i64, i64, i64) = db.query_row(&sql, params![from, to], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        // Scheduled transfers are stored as positive amounts and listed as outgoing;
        // scheduled direct debits are incoming.
        let mut t = PlannedTotals {
            count: u32::try_from(count).unwrap_or(u32::MAX),
            outgoing_cents: out.saturating_neg(),
            incoming_cents: inc,
        };
        // Standing orders only exist as computed executions (few orders, no row load of
        // the transfers needed).
        let parse = |s: &str| jiff::civil::Date::strptime("%Y-%m-%d", s).ok();
        if let Some(f) = parse(&from) {
            let end = to.as_deref().and_then(parse);
            for p in crate::standing_orders::planned_executions(&db, f, end, &account_ids)? {
                t.count += 1;
                if p.amount_cents < 0 {
                    t.outgoing_cents = t.outgoing_cents.saturating_add(p.amount_cents);
                } else {
                    t.incoming_cents = t.incoming_cents.saturating_add(p.amount_cents);
                }
            }
        }
        Ok(t)
    }
}

/// Marks the planned payments of `account_id` the bank has booked by now as settled (#1881,
/// #1900; `settled_ms`, the row stays so a vault merge cannot bring the order back): the
/// same amount, booked on or after the day the order was placed. Only orders with an
/// execution date from today on are matched; among those the earliest execution date goes
/// first, so an order already past its date cannot take the booking of a listed one.
/// Three passes: a booking carrying the order's end-to-end id first, then one with the exact
/// IBAN, then one without an IBAN on either side. A booking with another end-to-end id than
/// an order with a recipient IBAN is another payment (same amount to the same payee) and never
/// settles it (batch sum rows have no IBAN and carry a local id the bank never sees); an id
/// missing on either side (or SEPA's `NOTPROVIDED`) leaves the IBAN match to decide. So does a
/// key made up without a reference, unless the order has a number: that one is settled when the
/// list lacks it.
/// A booking settles one order only: only the bookings this fetch inserted or adopted
/// (`fetched`, their ids) count, so a later fetch cannot use the same booking for a second
/// order. Pending/held rows are no bookings. Orders the bank executes early or on another
/// day (weekend, holiday) would otherwise stay until their date has passed.
/// An order the bank just listed as open (`confirmed`, #3660) is settled by its end-to-end id
/// only: another payment of the same amount to the same payee must not take it. A reference
/// that several orders share does not tell them apart then either.
pub(crate) fn drop_booked(
    db: &Connection,
    account_id: i64,
    fetched: &std::collections::HashSet<i64>,
    confirmed: &std::collections::HashSet<i64>,
) -> CoreResult<()> {
    struct Order {
        id: i64,
        iban: String,
        signed: i64,
        since: String,
        e2e: String,
        /// Another order had the reference first.
        shared: bool,
    }
    if fetched.is_empty() {
        return Ok(());
    }
    let mut q = db.prepare(
        "SELECT id, recipient_iban, amount_cents, kind,
                date(created_ms / 1000, 'unixepoch', 'localtime'),
                COALESCE(end_to_end_id, ''), bank_order_id
         FROM planned_transfers
         WHERE account_id = ?1 AND settled_ms IS NULL AND execution_date >= ?2
         ORDER BY execution_date, id",
    )?;
    let orders: Vec<Order> = q
        .query_map(params![account_id, today()], |r| {
            let cents: i64 = r.get(2)?;
            let kind: String = r.get(3)?;
            let (key, number): (String, String) = (r.get(5)?, r.get(6)?);
            let own = own_reference(&key).to_string();
            Ok(Order {
                id: r.get(0)?,
                iban: r.get(1)?,
                signed: if kind == "debit" { cents } else { -cents },
                since: r.get(4)?,
                shared: key.starts_with(TAKEN_REFERENCE),
                e2e: if own.is_empty() && !number.is_empty() {
                    key
                } else {
                    own
                },
            })
        })?
        .collect::<Result<_, _>>()?;
    if orders.is_empty() {
        return Ok(());
    }
    let now_ms = crate::dates::now_ms();
    let norm = |s: &str| s.split_whitespace().collect::<String>().to_uppercase();
    // SEPA's placeholder for "no end-to-end id" counts as none
    let ref_id = |s: &str| {
        let s = s.trim();
        if s.eq_ignore_ascii_case("NOTPROVIDED") {
            String::new()
        } else {
            s.to_string()
        }
    };
    let mut used: std::collections::HashSet<i64> = Default::default();
    let mut find = db.prepare(
        "SELECT id, COALESCE(counterparty_iban, ''), COALESCE(end_to_end_id, '') FROM transactions
         WHERE account_id = ?1 AND deleted_ms IS NULL AND amount_cents = ?2
           AND booking_date >= ?3
           AND external_id NOT LIKE 'pending-%' AND external_id NOT LIKE 'advanzia-hold-%'
         ORDER BY booking_date, id",
    )?;
    // Pass 0: same end-to-end id; pass 1: exact IBAN, so an order without a better booking
    // cannot take the booking of another order; pass 2: no IBAN on either side.
    let mut open = orders;
    for pass in 0..3 {
        let mut left = Vec::new();
        for order in open {
            let cands: Vec<(i64, String, String)> = find
                .query_map(params![account_id, order.signed, order.since], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?
                .collect::<Result<_, _>>()?;
            let mine = ref_id(&order.e2e);
            let hit = cands.iter().find(|(tid, tiban, te2e)| {
                if used.contains(tid) || !fetched.contains(tid) {
                    return false;
                }
                let theirs = ref_id(te2e);
                if !mine.is_empty() && !theirs.is_empty() && !order.iban.is_empty() {
                    // both carry an id and the order names a payee: the id alone decides
                    let safe = !(order.shared && confirmed.contains(&order.id));
                    return pass == 0 && mine == theirs && safe;
                }
                if confirmed.contains(&order.id) {
                    return false;
                }
                match pass {
                    0 => false,
                    1 => !order.iban.is_empty() && norm(&order.iban) == norm(tiban),
                    _ => {
                        order.iban.is_empty()
                            || tiban.is_empty()
                            || norm(&order.iban) == norm(tiban)
                    }
                }
            });
            if let Some((tid, _, _)) = hit {
                used.insert(*tid);
                db.execute(
                    "UPDATE planned_transfers SET settled_ms = ?2 WHERE id = ?1",
                    params![order.id, now_ms],
                )?;
            } else {
                left.push(order);
            }
        }
        open = left;
    }
    Ok(())
}

/// A row of the other vault's `planned_transfers`.
struct OtherOrder {
    account_id: i64,
    end_to_end_id: String,
    execution_date: String,
    recipient_name: String,
    recipient_iban: String,
    amount_cents: i64,
    purpose: String,
    created_ms: i64,
    kind: String,
    settled_ms: Option<i64>,
    bank_order_id: String,
    can_change: bool,
    can_delete: bool,
}

/// Vault merge: adds the other vault's scheduled transfers we do not have yet; account ids are
/// mapped. A row is the same order when it has, in this order of precedence,
/// 1. the same `bank_order_id` (two devices fetched it, one of them under the id the bank
///    echoes, the other under a made-up one),
/// 2. the same `end_to_end_id`, date, IBAN and amount,
/// 3. without number and reference on both sides, the same date, IBAN and amount,
/// 4. the same `end_to_end_id` and creation time: a copy from an earlier merge, changed at the
///    bank since,
/// 5. the same `end_to_end_id` alone: changed at the bank, or the next order with a reference
///    used again ("MIETE"). It is not added, but nothing is taken over from it either: the next
///    fetch of this vault knows which of the two it is.
///
/// All of this counts within the account only (#3660), a row belongs to one order of the other
/// vault, and each step runs for all orders before the next one.
///
/// Settled wins (#1900): an order either side has settled (booked, deleted, or no longer
/// listed by the bank) stays settled, so it does not come back from the other vault.
/// The bank's order id and what it allows (step 74) are taken over only where this vault has no
/// order id yet: a row never loses its number, and an unnumbered one gets it.
pub(crate) fn merge_attached(
    conn: &Connection,
    acc_map: &std::collections::HashMap<i64, i64>,
) -> CoreResult<()> {
    if !has_table(conn, "other", "planned_transfers")? {
        return Ok(());
    }
    // a column of the other vault, or the stand-in when it was written by an older schema
    let col = |name: &'static str, fallback: &'static str| -> CoreResult<&'static str> {
        Ok(if has_column(conn, "other", "planned_transfers", name)? {
            name
        } else {
            fallback
        })
    };
    let (kind_col, settled_col) = (col("kind", "'transfer'")?, col("settled_ms", "NULL")?);
    let (order_col, change_col, delete_col) = (
        col("bank_order_id", "''")?,
        col("can_change", "0")?,
        col("can_delete", "0")?,
    );
    let rows: Vec<OtherOrder> = {
        let mut q = conn.prepare(&format!(
            "SELECT account_id, end_to_end_id, execution_date, recipient_name, recipient_iban,
                    amount_cents, purpose, created_ms, {kind_col}, {settled_col},
                    {order_col}, {change_col}, {delete_col}
             FROM other.planned_transfers"
        ))?;
        let it = q.query_map([], |r| {
            Ok(OtherOrder {
                account_id: r.get(0)?,
                end_to_end_id: r.get(1)?,
                execution_date: r.get(2)?,
                recipient_name: r.get(3)?,
                recipient_iban: r.get(4)?,
                amount_cents: r.get(5)?,
                purpose: r.get(6)?,
                created_ms: r.get(7)?,
                kind: r.get(8)?,
                settled_ms: r.get(9)?,
                bank_order_id: r.get(10)?,
                can_change: r.get(11)?,
                can_delete: r.get(12)?,
            })
        })?;
        it.collect::<Result<_, _>>()?
    };
    let stored = stored_orders(conn)?;
    // rows an order of the other vault already belongs to
    let mut claimed: Vec<i64> = Vec::new();
    // per order the row and whether it is surely the same order
    let mut found: Vec<Option<(i64, bool)>> = vec![None; rows.len()];
    for pass in 0..5 {
        for (o, hit) in rows.iter().zip(&mut found) {
            let (None, Some(&mine)) = (&hit, acc_map.get(&o.account_id)) else {
                continue;
            };
            let same = |r: &StoredOrder| {
                r.holds(&o.execution_date, &o.recipient_iban, o.amount_cents)
                    && (r.number.is_empty()
                        || o.bank_order_id.is_empty()
                        || r.number == o.bank_order_id)
            };
            let reference = own_reference(&o.end_to_end_id);
            let fits = |r: &&StoredOrder| {
                r.account_id == mine
                    && r.kind == o.kind
                    && !claimed.contains(&r.id)
                    && match pass {
                        0 => !o.bank_order_id.is_empty() && r.number == o.bank_order_id,
                        1 => (r.key == o.end_to_end_id || r.has_reference(reference)) && same(r),
                        2 => {
                            r.number.is_empty()
                                && o.bank_order_id.is_empty()
                                && reference.is_empty()
                                && own_reference(&r.key).is_empty()
                                && same(r)
                        }
                        3 => r.has_reference(reference) && r.created_ms == o.created_ms,
                        _ => r.key == o.end_to_end_id || r.has_reference(reference),
                    }
            };
            *hit = stored.iter().find(fits).map(|r| (r.id, pass < 4));
            claimed.extend(hit.map(|(id, _)| id));
        }
    }
    for (o, local) in rows.into_iter().zip(found) {
        let Some(&mine) = acc_map.get(&o.account_id) else {
            continue;
        };
        match local {
            Some((_, false)) => {}
            Some((id, true)) => {
                // SQLite evaluates every SET expression against the row as it was
                conn.execute(
                    "UPDATE planned_transfers SET
                        settled_ms = coalesce(settled_ms, ?2),
                        can_change = CASE WHEN bank_order_id = '' AND ?3 <> '' THEN ?4
                                          ELSE can_change END,
                        can_delete = CASE WHEN bank_order_id = '' AND ?3 <> '' THEN ?5
                                          ELSE can_delete END,
                        bank_order_id = CASE WHEN bank_order_id = '' THEN ?3
                                             ELSE bank_order_id END
                     WHERE id = ?1",
                    params![
                        id,
                        o.settled_ms,
                        o.bank_order_id,
                        o.can_change,
                        o.can_delete
                    ],
                )?;
            }
            None => {
                let key = new_key(
                    conn,
                    own_reference(&o.end_to_end_id),
                    &o.bank_order_id,
                    &o.execution_date,
                    &o.recipient_iban,
                    o.amount_cents,
                )?;
                conn.execute(
                    "INSERT INTO planned_transfers(account_id, end_to_end_id, execution_date,
                            recipient_name, recipient_iban, amount_cents, purpose, created_ms,
                            kind, settled_ms, bank_order_id, can_change, can_delete)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                    params![
                        mine,
                        key,
                        o.execution_date,
                        o.recipient_name,
                        o.recipient_iban,
                        o.amount_cents,
                        o.purpose,
                        o.created_ms,
                        o.kind,
                        o.settled_ms,
                        o.bank_order_id,
                        o.can_change,
                        o.can_delete
                    ],
                )?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
