//! How far back a sync reaches (#1043): the setting `sync.days_back` and the
//! full fetch of a login.
//!
//! A login added by the user, or switched from comdirect's API to FinTS
//! (#3155), is marked for a full fetch. Its next full sync the user starts
//! reaches back the chosen period for every account, also for accounts that
//! already have bookings, and once that sync is stored the login goes on from
//! each account's newest booking ([`since_window`]).
//! Automatic syncs and syncs of one account start an account without
//! bookings at most [`QUIET_MAX_DAYS`] back: beyond that many banks want a
//! TAN. Catching up from an account's newest booking is the same in every
//! sync, however long ago it was, so no gap is ever skipped. A connector that
//! knows when an account was last listed completely may start it no earlier
//! than shortly before that listing ([`since_after_listing`]).
//!
//! [`since_window`]: super::since_window

use rusqlite::{Connection, OptionalExtension, params};

use serde_json::Value;

use crate::error::{CoreError, CoreResult};
use crate::i18n::trf;
use crate::models::ConnectorKind;
use crate::secret::SecretJson;
use crate::vault::Vault;

/// Vault setting: how far the first fetch of a new login reaches back.
pub(crate) const DAYS_BACK_KEY: &str = "sync.days_back";

/// The first-fetch period of a sync that must not ask for an approval: PSD2
/// lets banks show 90 days of bookings without one.
pub(crate) const QUIET_MAX_DAYS: i64 = 90;

/// How far back a full fetch reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum HistoryRange {
    /// As far back as the bank delivers.
    Maximum,
    Days {
        days: u32,
    },
}

impl HistoryRange {
    /// From a setting value: `max` or a number of days; anything else (also 0,
    /// which would fetch nothing) is the earlier default of 90 days.
    pub(crate) fn parse(value: &str) -> Self {
        match value.trim() {
            "max" => Self::Maximum,
            v => Self::Days {
                days: v.parse().ok().filter(|d| *d > 0).unwrap_or(90),
            },
        }
    }

    fn setting_value(self) -> String {
        match self {
            Self::Maximum => "max".into(),
            Self::Days { days } => days.to_string(),
        }
    }

    /// Days back for `kind`, never more than its connector reaches ([`max_days`]).
    pub(crate) fn days(self, kind: ConnectorKind) -> i64 {
        match self {
            Self::Maximum => max_days(kind),
            Self::Days { days } => i64::from(days).min(max_days(kind)),
        }
    }
}

/// Further back than any of these banks keeps bookings: a connector stops
/// where the bank's history ends.
const LONGEST_DAYS: i64 = 3650;

/// How far back "Maximum" reaches for a connector.
fn max_days(kind: ConnectorKind) -> i64 {
    match kind {
        // the bank's storage period from its parameters cuts it further (`fints::statements`)
        ConnectorKind::FinTsGeneric
        | ConnectorKind::VolksbankKasselGoettingen
        | ConnectorKind::Direkt1822 => LONGEST_DAYS,
        // An account's first sync already asks for the longest history the
        // consent allows (`strategy=longest`). PSD2 banks show more than 90
        // days only right after a strong authentication (the consent), so a
        // start date further back may be refused later.
        ConnectorKind::EnableBanking
        | ConnectorKind::AmericanExpress
        | ConnectorKind::AmazonVisa => QUIET_MAX_DAYS,
        // The start date never reaches the bank: these read everything, or page
        // back from the newest booking and stop there.
        ConnectorKind::TradeRepublic
        | ConnectorKind::Bunq
        | ConnectorKind::Monefit
        | ConnectorKind::Bitpanda
        | ConnectorKind::BitcoinDe
        | ConnectorKind::AyvensBank
        | ConnectorKind::HanseaticBank
        | ConnectorKind::Bhw
        | ConnectorKind::LbsSued
        | ConnectorKind::Uberspace
        | ConnectorKind::Ibkr
        | ConnectorKind::ScalableCapital
        | ConnectorKind::Trading212 => LONGEST_DAYS,
        // The start date goes to the bank; a refusal in the full fetch is tried
        // again with 90 days ([`retry_since`], Volkswagen Bank: its own check).
        ConnectorKind::Comdirect
        | ConnectorKind::Kontist
        | ConnectorKind::VolkswagenBank
        | ConnectorKind::BwBankCard => LONGEST_DAYS,
        // the transaction search reaches three years back
        ConnectorKind::PayPal => 1090,
        // The portal keeps two years and the connector stops there itself.
        // Opel and Ford Money: dates in a web form, where a refused start date
        // need not show as an error; the longest period that could be chosen before.
        // FFB sends the start date (`datumVon`) and has no retry yet.
        ConnectorKind::Easybank
        | ConnectorKind::OpelDirektbank
        | ConnectorKind::FordMoney
        | ConnectorKind::Ffb => 730,
        // the start date is not used: the whole history or what the portal shows
        ConnectorKind::AlteLeipziger
        | ConnectorKind::Advanzia
        | ConnectorKind::Fnz
        | ConnectorKind::Dab
        | ConnectorKind::Quirion
        | ConnectorKind::Sharinbox
        | ConnectorKind::EquatePlus
        | ConnectorKind::Finpension
        | ConnectorKind::SchwaebischHall
        | ConnectorKind::AmazonOrders
        | ConnectorKind::BitcoinCore
        | ConnectorKind::AxaShareplan
        | ConnectorKind::UnionInvestment
        | ConnectorKind::BerghausCie
        | ConnectorKind::Raisin
        | ConnectorKind::Edenred
        | ConnectorKind::Bitcoin
        | ConnectorKind::Ethereum
        | ConnectorKind::GoAndGrow
        | ConnectorKind::AirPlus => LONGEST_DAYS,
    }
}

/// Start date of a second try after the bank answered a request from `since`
/// with `err`: 90 days back, when `since` reached further and the bank refused
/// the request (its answer, not a failed login, a rate limit, a failure on its
/// side or an incomplete list). Otherwise `err` again. A bare 200 says nothing
/// about the failure (a GraphQL error without a status of its own). Only for
/// the login's full fetch (`full_fetch`): the first fetch must not fail on its
/// period, while an ordinary sync that fetched only the last 90 days would
/// skip the bookings between its newest one and them for good. Volkswagen Bank
/// has its own check, which also covers an ordinary sync.
pub(crate) fn retry_since(since: &str, full_fetch: bool, err: CoreError) -> CoreResult<String> {
    let shorter = crate::dates::iso(crate::dates::today() - crate::dates::days(QUIET_MAX_DAYS));
    let refused = match &err {
        // a client error status, or the bank's own non-numeric code (VW `Status`)
        CoreError::Bank { code, .. } => code.parse::<u16>().map_or(true, |c| {
            (400..500).contains(&c) && !matches!(c, 401 | 403 | 429)
        }),
        _ => false,
    };
    if full_fetch && refused && since < shorter.as_str() {
        Ok(shorter)
    } else {
        Err(err)
    }
}

/// Warning of a sync whose start date for `account_ref` the bank refused
/// ([`retry_since`]): says from when on bookings were fetched, as older ones
/// are missing (also a stretch between an account's newest stored booking and
/// that date, which later syncs do not fetch).
pub(crate) fn refused_warning(account_ref: &str, fetched_since: &str) -> String {
    let date = match crate::dates::parse_iso(fetched_since) {
        Some(d) => format!("{:02}.{:02}.{}", d.day(), d.month(), d.year()),
        None => fetched_since.to_string(),
    };
    trf(
        "{0}: Die Bank hat den angeforderten Zeitraum abgelehnt. Abgerufen wurden nur die Umsätze ab dem {1}, ältere fehlen.",
        &[&account_ref, &date],
    )
}

/// Start date of an account whose bookings were last listed completely on
/// `listed_on` (`YYYY-MM-DD`, empty = unknown), from `since` (its newest booking
/// minus 10 days, #3342): bookings older than 10 days before that listing were
/// already asked for, so an account without bookings for months starts
/// [`QUIET_MAX_DAYS`] back, which banks show without an approval, instead of
/// asking for years the bank refuses. A start within that period stays.
pub(crate) fn since_after_listing(
    since: &str,
    listed_on: &str,
    today: jiff::civil::Date,
) -> String {
    let Some(listed) = crate::dates::parse_iso(listed_on) else {
        return since.to_string();
    };
    let bound = crate::dates::iso(
        (listed - crate::dates::days(10)).min(today - crate::dates::days(QUIET_MAX_DAYS)),
    );
    if since < bound.as_str() {
        bound
    } else {
        since.to_string()
    }
}

/// The period an account's bookings were read for without a gap: every day from
/// `from` to `on` (`YYYY-MM-DD`). FinTS keeps one per account.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ListedPeriod {
    from: String,
    on: String,
}

impl ListedPeriod {
    /// Start of the account's next listing, from its `own` start:
    /// [`since_after_listing`], unless `own` lies before what was read.
    pub(crate) fn next_start(&self, own: &str, today: jiff::civil::Date) -> String {
        if own < self.from.as_str() {
            own.to_string()
        } else {
            since_after_listing(own, &self.on, today)
        }
    }

    /// The period read once a complete listing from `start` is added to `earlier`.
    pub(crate) fn after_listing(
        earlier: Option<&Self>,
        start: &str,
        today: jiff::civil::Date,
    ) -> Self {
        let from = match earlier {
            Some(e) if start <= e.on.as_str() => start.min(e.from.as_str()),
            _ => start,
        };
        Self {
            from: from.to_string(),
            on: crate::dates::iso(today),
        }
    }
}

/// Start of an account's booked listing, and whether that listing, once
/// complete, may become the account's new listing day (#3342). `history_done`:
/// its whole history was read once; `listed_on`: the day of its last complete
/// listing (empty = none yet). A pending shorter period
/// ([`ConnectContext::bounded_history_from`]) wins. A listing from later than
/// the account's own start leaves out what lies before and keeps the day, unless
/// the account has none yet (state of an older version) and the listing covers
/// the [`QUIET_MAX_DAYS`] banks show without an approval: further back may be
/// refused, so without that the account could never get a day. A skipped
/// account (its bookings are not stored) never records it.
///
/// [`ConnectContext::bounded_history_from`]: super::ConnectContext::bounded_history_from
pub(crate) fn listing_start(
    ctx: &super::ConnectContext,
    account_ref: &str,
    history_done: bool,
    listed_on: &str,
    today: jiff::civil::Date,
) -> (String, bool) {
    let own = ctx.since_for(account_ref);
    let own = if history_done {
        since_after_listing(own, listed_on, today)
    } else {
        own.to_string()
    };
    let start = ctx
        .bounded_history_from
        .clone()
        .unwrap_or_else(|| own.clone());
    let quiet = crate::dates::iso(today - crate::dates::days(QUIET_MAX_DAYS));
    let reaches_back = start <= own || (listed_on.is_empty() && start <= quiet);
    (
        start,
        reaches_back && !ctx.skipped_accounts.contains(account_ref),
    )
}

/// Vault setting key: the period (`max` or days) of the login's pending full fetch.
fn key(connection_id: i64) -> String {
    format!("sync.history.{connection_id}")
}

/// A Visa portal session must not acknowledge a later, identical request.
/// Keep the range value compatible with existing vaults and other sync routes.
fn instance_key(connection_id: i64) -> String {
    format!("sync.history.instance.{connection_id}")
}

pub(crate) fn pending_instance(db: &Connection, connection_id: i64) -> CoreResult<Option<String>> {
    Vault::setting_inner(db, &instance_key(connection_id))
}

/// Absolute lower bound of a partially stored Visa history, with an import
/// instance to prevent a concurrent sheet from acknowledging newer work.
fn visa_retry_key(connection_id: i64) -> String {
    format!("sync.history.visa_retry.{connection_id}")
}

pub(crate) fn visa_retry_snapshot(
    db: &Connection,
    connection_id: i64,
) -> CoreResult<Option<String>> {
    Vault::setting_inner(db, &visa_retry_key(connection_id))
}

// A legacy login without a proven listing has no date boundary yet. Its
// retry is distinct from an explicitly requested maximum.
fn visa_cutoff(since: &str) -> &str {
    if since == "max" || (since.len() == 10 && crate::dates::parse_iso(since).is_some()) {
        since
    } else {
        "unverified"
    }
}

pub(crate) fn visa_retry_bound(value: &str) -> &str {
    visa_cutoff(value.split_once('|').map_or("", |(cutoff, _)| cutoff))
}

// Only an acknowledged portal listing may advance this checkpoint. The
// account's creation stamp prevents a replacement from inheriting it.
fn visa_verified_key(connection_id: i64) -> String {
    format!("sync.history.visa_verified.{connection_id}")
}

pub(crate) fn visa_verified_on(
    db: &Connection,
    connection_id: i64,
    account: (i64, i64),
) -> CoreResult<Option<jiff::civil::Date>> {
    let prefix = format!("{}|{}|", account.0, account.1);
    Ok(Vault::setting_inner(db, &visa_verified_key(connection_id))?
        .as_deref()
        .and_then(|value| value.strip_prefix(&prefix))
        .and_then(crate::dates::parse_iso)
        .filter(|date| *date <= crate::dates::today()))
}

pub(crate) fn record_visa_verified(
    db: &Connection,
    connection_id: i64,
    account: (i64, i64),
    started_on: &str,
) -> CoreResult<()> {
    let date = crate::dates::parse_iso(started_on)
        .filter(|date| *date <= crate::dates::today())
        .ok_or_else(|| CoreError::InvalidInput {
            message: "Invalid Visa listing date".into(),
        })?;
    let date = crate::dates::iso(date);
    let value = format!("{}|{}|{date}", account.0, account.1);
    Vault::set_setting_inner(db, &visa_verified_key(connection_id), &value)
}

fn visa_choice_matches(
    db: &Connection,
    connection_id: i64,
    instance: Option<&str>,
) -> CoreResult<bool> {
    let connector: Option<String> = db
        .query_row(
            "SELECT connector FROM bank_connections WHERE id = ?1 AND deleted_ms IS NULL",
            [connection_id],
            |r| r.get(0),
        )
        .optional()?;
    if connector.as_deref().and_then(ConnectorKind::from_str) != Some(ConnectorKind::AmazonVisa) {
        return Ok(false);
    }
    Ok(pending_instance(db, connection_id)?.as_deref() == instance)
}

fn visa_request_matches(
    db: &Connection,
    connection_id: i64,
    request: Option<&str>,
    instance: Option<&str>,
) -> CoreResult<bool> {
    let choice_matches = visa_choice_matches(db, connection_id, instance)?;
    Ok(choice_matches && pending(db, connection_id)?.as_deref() == request)
}

/// Remember the earlier of the requested and outstanding bounds before
/// importing anything. Only a capture covering that bound may retire it.
/// A newer, different sheet's partial import must not be retired by an
/// older snapshot, even when both use the same cutoff.
pub(crate) fn remember_visa_cutoff(
    db: &Connection,
    connection_id: i64,
    since: Option<&str>,
    starting_marker: Option<&str>,
    session: &str,
    choice: (Option<&str>, Option<&str>),
) -> CoreResult<Option<String>> {
    let current = pending(db, connection_id)?;
    let compatible = current.is_none() || current.as_deref() == choice.0;
    if !compatible || !visa_choice_matches(db, connection_id, choice.1)? {
        // A newly saved range (including cancellation) supersedes this sheet.
        return Ok(None);
    }
    let Some(bound) = since else {
        return Ok(None);
    };
    let requested = visa_cutoff(bound);
    let prior = visa_retry_snapshot(db, connection_id)?;
    let own = prior.is_none()
        || prior.as_deref() == starting_marker
        || prior
            .as_deref()
            .and_then(|value| value.split_once('|'))
            .is_some_and(|(_, owner)| owner == session);
    let cutoff = match prior.as_deref().map(visa_retry_bound) {
        Some("max") => "max",
        Some(_) if requested == "max" => "max",
        Some("unverified") => "unverified",
        Some(_) if requested == "unverified" => "unverified",
        Some(prior) => prior.min(requested),
        None => requested,
    };
    let owner = if own {
        session.to_owned()
    } else {
        uuid::Uuid::new_v4().to_string()
    };
    let receipt = format!("{cutoff}|{owner}");
    Vault::set_setting_inner(db, &visa_retry_key(connection_id), &receipt)?;
    Ok((own && cutoff == requested).then_some(receipt))
}

pub(crate) fn finish_visa_cutoff(
    db: &Connection,
    connection_id: i64,
    receipt: &str,
    request: Option<&str>,
    instance: Option<&str>,
) -> CoreResult<bool> {
    if visa_retry_snapshot(db, connection_id)?.as_deref() != Some(receipt)
        || !visa_choice_matches(db, connection_id, instance)?
    {
        return Ok(false);
    }
    if let Some(current) = pending(db, connection_id)? {
        return if Some(current.as_str()) == request {
            finish_visa(db, connection_id, &current, instance)
        } else {
            Ok(false)
        };
    }
    // The same choice may already have completed while this sheet was open.
    // Its generation still agrees; no later selection can be retired here.
    db.execute(
        "DELETE FROM settings WHERE key = ?1 AND value = ?2",
        params![visa_retry_key(connection_id), receipt],
    )?;
    Ok(true)
}

/// The days the first fetch of an account without bookings reaches back
/// (`sync.days_back`); `user_full_sync`: a full sync the user started.
pub(crate) fn first_fetch_days(
    db: &Connection,
    kind: ConnectorKind,
    user_full_sync: bool,
) -> CoreResult<i64> {
    let value = Vault::setting_inner(db, DAYS_BACK_KEY)?.unwrap_or_default();
    let days = HistoryRange::parse(&value).days(kind);
    Ok(if user_full_sync {
        days
    } else {
        days.min(QUIET_MAX_DAYS)
    })
}

/// The stored value of the login's pending full fetch.
pub(crate) fn pending(db: &Connection, connection_id: i64) -> CoreResult<Option<String>> {
    Vault::setting_inner(db, &key(connection_id))
}

/// Marks a login the user just added or switched to FinTS for a full fetch
/// with the period of `sync.days_back`.
pub(crate) fn request_default(db: &Connection, connection_id: i64) -> CoreResult<()> {
    request_first_fetch(db, connection_id, None)
}

/// A deliberate next-fetch selection supersedes its earlier retry obligation.
/// An empty range is the explicit choice to continue from the newest booking.
/// Keep the generation even in that case, to reject a stale sheet's writes.
fn replace_visa_request(db: &Connection, connection_id: i64, range: &str) -> CoreResult<()> {
    db.execute(
        "INSERT INTO settings(key, value, is_secret) VALUES (?1, ?2, 0), (?3, ?4, 0), (?5, '', 0)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, is_secret = excluded.is_secret",
        params![
            key(connection_id),
            range,
            instance_key(connection_id),
            uuid::Uuid::new_v4().to_string(),
            visa_retry_key(connection_id)
        ],
    )?;
    Ok(())
}

pub(crate) fn request_first_fetch(
    db: &Connection,
    connection_id: i64,
    range: Option<HistoryRange>,
) -> CoreResult<()> {
    let range = match range {
        Some(range) => range,
        None => HistoryRange::parse(&Vault::setting_inner(db, DAYS_BACK_KEY)?.unwrap_or_default()),
    };
    let connector: Option<String> = db
        .query_row(
            "SELECT connector FROM bank_connections WHERE id = ?1",
            [connection_id],
            |r| r.get(0),
        )
        .optional()?;
    if connector.as_deref().and_then(ConnectorKind::from_str) == Some(ConnectorKind::AmazonVisa) {
        replace_visa_request(db, connection_id, &range.setting_value())
    } else {
        Vault::set_setting_inner(db, &key(connection_id), &range.setting_value())
    }
}

/// The full fetch with `value` by a sync of `kind` is stored: later syncs go on
/// incrementally. A period asked for in the meantime stays, and so does the one of
/// a login switched to another way while this fetch ran (comdirect, #3252): it
/// belongs to the new way.
pub(crate) fn finish(
    db: &Connection,
    connection_id: i64,
    kind: ConnectorKind,
    value: &str,
) -> CoreResult<()> {
    let connector: Option<String> = db
        .query_row(
            "SELECT connector FROM bank_connections WHERE id = ?1",
            [connection_id],
            |r| r.get(0),
        )
        .optional()?;
    if connector.as_deref().and_then(ConnectorKind::from_str) != Some(kind) {
        return Ok(());
    }
    db.execute(
        "DELETE FROM settings WHERE key = ?1 AND value = ?2",
        params![key(connection_id), value],
    )?;
    Ok(())
}

/// The Visa portal holds a snapshot of both the range and its instance.
/// Legacy requests have no instance until the next save; any new save replaces it.
pub(crate) fn finish_visa(
    db: &Connection,
    connection_id: i64,
    value: &str,
    instance: Option<&str>,
) -> CoreResult<bool> {
    if !visa_request_matches(db, connection_id, Some(value), instance)? {
        return Ok(false);
    }
    // Keep the selection generation after completion as well. A sheet that
    // started before a completed fetch can still pin its own partial cutoff,
    // but it cannot revive a deliberately replaced or cancelled choice.
    db.execute(
        "DELETE FROM settings WHERE key IN (?1, ?2)",
        params![key(connection_id), visa_retry_key(connection_id)],
    )?;
    Ok(true)
}

/// The connector state a full fetch starts from: a connector that remembers
/// an account's whole history as fetched (Enable Banking: `history_done`, the
/// first sync asks for the longest history the consent allows) asks again.
/// Only this sync's copy changes; other states stay as they are.
pub(crate) fn state_for_full_fetch(state: SecretJson) -> CoreResult<SecretJson> {
    let reset = state.with_value(|v| {
        let accounts = v.get_mut("accounts").and_then(Value::as_array_mut)?;
        let mut changed = false;
        for a in accounts.iter_mut().filter_map(Value::as_object_mut) {
            if a.get("history_done") == Some(&Value::Bool(true)) {
                a.insert("history_done".into(), Value::Bool(false));
                changed = true;
            }
        }
        changed.then(|| SecretJson::encode(v))
    });
    match reset {
        Some(encoded) => Ok(encoded?),
        None => Ok(state),
    }
}

/// Forgets the pending full fetch of a deleted login.
pub(crate) fn clear(db: &Connection, connection_id: i64) -> CoreResult<()> {
    db.execute(
        "DELETE FROM settings WHERE key IN (?1, ?2, ?3, ?4)",
        params![
            key(connection_id),
            instance_key(connection_id),
            visa_retry_key(connection_id),
            visa_verified_key(connection_id)
        ],
    )?;
    Ok(())
}

/// Drops stored Bitcoin.de ledger pagination cursors while preserving
/// `last_nonce` and `tracked_currencies`.
fn clear_bitcoin_de_cursors(db: &Connection, connection_id: i64) -> CoreResult<()> {
    let raw: Option<SecretJson> = db
        .query_row(
            "SELECT state_json FROM bank_connections WHERE id = ?1 AND deleted_ms IS NULL",
            [connection_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(state) = raw.filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let cleared = state.with_value(|v| {
        let obj = v.as_object_mut()?;
        obj.remove("ledger_cursors")?;
        Some(SecretJson::encode(v))
    });
    if let Some(updated) = cleared {
        db.execute(
            "UPDATE bank_connections SET state_json = ?1 WHERE id = ?2 AND deleted_ms IS NULL",
            params![updated?, connection_id],
        )?;
    }
    Ok(())
}

#[uniffi::export]
impl Vault {
    /// The next full sync the user starts for this login reaches back `range`
    /// for every account, also those that already have bookings (#1043);
    /// later syncs go on from each account's newest booking. Beyond 90 days
    /// many banks ask for a TAN.
    pub fn request_full_history(
        &self,
        connection_id: i64,
        range: HistoryRange,
    ) -> Result<(), CoreError> {
        let db = self.db()?;
        let connector: Option<String> = db
            .query_row(
                "SELECT connector FROM bank_connections WHERE id = ?1 AND deleted_ms IS NULL",
                [connection_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(connector) = connector else {
            return Err(CoreError::NotFound {
                what: trf("Bankverbindung {0}", &[&connection_id]),
            });
        };
        let tx = db.unchecked_transaction()?;
        if ConnectorKind::from_str(&connector) == Some(ConnectorKind::BitcoinDe) {
            clear_bitcoin_de_cursors(&tx, connection_id)?;
        }
        request_first_fetch(&tx, connection_id, Some(range))?;
        tx.commit()?;
        Ok(())
    }

    /// No full fetch for this login: its next sync goes on from each
    /// account's newest booking.
    pub fn cancel_full_history(&self, connection_id: i64) -> Result<(), CoreError> {
        let db = self.db()?;
        let connector: Option<String> = db
            .query_row(
                "SELECT connector FROM bank_connections WHERE id = ?1 AND deleted_ms IS NULL",
                [connection_id],
                |r| r.get(0),
            )
            .optional()?;
        let tx = db.unchecked_transaction()?;
        match connector.as_deref().and_then(ConnectorKind::from_str) {
            Some(ConnectorKind::AmazonVisa) => replace_visa_request(&tx, connection_id, "")?,
            Some(ConnectorKind::BitcoinDe) => {
                clear_bitcoin_de_cursors(&tx, connection_id)?;
                clear(&tx, connection_id)?;
            }
            _ => clear(&tx, connection_id)?,
        }
        tx.commit()?;
        Ok(())
    }

    /// The period the next full sync of this login reaches back, while that
    /// full fetch is pending.
    pub fn pending_full_history(
        &self,
        connection_id: i64,
    ) -> Result<Option<HistoryRange>, CoreError> {
        let db = self.db()?;
        Ok(pending(&db, connection_id)?.map(|v| HistoryRange::parse(&v)))
    }
}
