//! Advanzia browser adapter, ported from the private 9a3d7a6 implementation (#177).
//! Authentication stays in the frontend browser. Transaction JSON, the checked
//! balance and statement data cross the FFI boundary. No cookie, password or OTP
//! enters this module.
use super::{
    BankConnector, ChallengeResponse, ConnectContext, FetchResult, Phase, RemoteAccount,
    SyncSummary,
};
use crate::{
    error::{CoreError, CoreResult},
    i18n::tr,
    models::{AccountKind, ConnectorKind},
    secret::SecretJson,
    vault::{Vault, connections::store_state},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
mod compatibility;
pub(super) use compatibility::LEGACY_HOLD_PREFIX;
pub(crate) use compatibility::is_hold as is_advanzia_hold;
pub(crate) mod matches;
mod parser;
mod settings;
pub(crate) use settings::rekey_gebuhrenfrei;
mod statements;
mod tagesgeld;
use parser::{parse_captures, parse_card_amounts};
#[cfg(test)]
mod compatibility_tests;
#[cfg(test)]
mod matches_tests;
#[cfg(test)]
mod portal_tests;
#[cfg(test)]
mod tests;

pub(crate) const HOLD_PREFIX: &str = "pending-hold-portal-advanzia-";

/// A report can restore a snapshot withdrawal, but never a user tombstone.
pub(super) fn report_open_hold(db: &Connection, id: i64, observed_ms: i64) -> CoreResult<bool> {
    crate::sync_merge::restore_withdrawn_booking(db, id, observed_ms)
}

/// Stamp the withdrawal as reversible while keeping it hidden in booking queries.
pub(super) fn withdraw_hold(db: &Connection, id: i64, observed_ms: i64) -> CoreResult<()> {
    crate::sync_merge::withdraw_booking(db, id, observed_ms)
}

fn invalid(message: &'static str) -> CoreError {
    CoreError::invalid(format!("Advanzia: {}", tr(message)))
}
fn account_ref(id: &str) -> String {
    format!("advanzia:{id}")
}
fn uuid(raw: &str) -> CoreResult<String> {
    uuid::Uuid::parse_str(raw)
        .map(|u| u.to_string())
        .map_err(|_| invalid("Ungültige Konto-Zuordnung."))
}

pub(crate) fn bank_descriptor(kind: ConnectorKind) -> super::BankDescriptor {
    super::BankDescriptor {
        kind, name: "Advanzia Bank".into(), protocol: tr("Web-Login mit SMS- oder App-Freigabe").into(),
        bank_code: String::new(), sf_symbol: "creditcard.fill".into(),
        login_label: tr("Advanzia-Benutzername").into(),
        secret_label: tr("(Anmeldung im Browser-Fenster)").into(), required_settings: vec![],
        note: tr("Inoffizielle Web-Schnittstelle: Kreditkartenumsätze (mein.advanzia.com, mein.gebuhrenfrei.com) oder Tagesgeldkonto (mein.advanziakonto.com). Beim Hinzufügen das Portal wählen. SMS-Code im Bankfenster eingeben oder in der Advanzia-App bestätigen. Getrennte Sitzungen für verschiedene Logins. Die Nutzung kann gegen Nutzungsbedingungen verstoßen.").into(),
    }
}

pub struct WebOnlyConnector;
#[async_trait::async_trait]
impl BankConnector for WebOnlyConnector {
    async fn begin(&mut self, _: &ConnectContext) -> CoreResult<Phase> {
        Err(CoreError::BrowserLoginRequired {
            message: tr(
                "Bitte bei Advanzia im Bankfenster anmelden und die gewählte Freigabe bestätigen.",
            )
            .into(),
        })
    }
    async fn respond(&mut self, ctx: &ConnectContext, _: ChallengeResponse) -> CoreResult<Phase> {
        self.begin(ctx).await
    }
    async fn fetch(&mut self, _: &ConnectContext) -> CoreResult<FetchResult> {
        Err(CoreError::BrowserLoginRequired {
            message: tr("Bitte Advanzia im Bankfenster abrufen.").into(),
        })
    }
}

#[derive(Debug, Clone, uniffi::Record)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AdvanziaProfile {
    /// Random per-vault connection namespace, never a sequential connection id.
    pub profile_id: String,
    pub bank_account_id: Option<String>,
    pub has_account: bool,
    pub auth_method: String,
    /// `card` (mein.advanzia.com), `gebuhrenfrei` (mein.gebuhrenfrei.com) or
    /// `tagesgeld` (mein.advanziakonto.com).
    pub portal: String,
    /// Existing legacy account requiring one explicit confirmation, never a guessed card.
    pub legacy_account_id: Option<i64>,
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    profile_id: String,
    #[serde(default = "settings::default_method")]
    auth_method: String,
    #[serde(default = "settings::default_portal")]
    portal: String,
    #[serde(default)]
    login_scope: String,
    bank_account_id: Option<String>,
    // Retain the old ledger on disk for versions that still use it.
    #[serde(default, skip_serializing_if = "HashSet::is_empty")]
    settled_posts: HashSet<String>,
    // Import-only command, removed before state is stored; binds atomically with bookings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target_account_id: Option<i64>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    import_aliases: HashMap<String, String>,
}
/// Before a deleted login loses its state: its profile names the browser data store
/// and the stored password the app keeps for it, so it goes on the list of stores
/// the app removes, unless another live login uses the same profile.
pub(crate) fn list_profile_for_removal(db: &Connection, id: i64) -> CoreResult<()> {
    list_unused_profile(db, &profile_of(db, id)?)
}

fn list_unused_profile(db: &Connection, profile: &str) -> CoreResult<()> {
    if profile.is_empty() || profile_in_use(db, profile)? {
        return Ok(());
    }
    Vault::add_portal_store_removal(db, profile)
}

/// Stores `state` under a new random profile for the current user name. The old profile goes on
/// the removal list like that of a deleted login, but only after the new state is stored: until
/// then this login itself still uses it. Caller holds the transaction.
fn store_with_new_profile(db: &Connection, id: i64, state: &mut State) -> CoreResult<()> {
    let new = uuid::Uuid::new_v4().to_string();
    let old = std::mem::replace(&mut state.profile_id, new);
    state.login_scope = login_scope(db, id)?;
    store_state(db, id, &encode_state(state)?)?;
    list_unused_profile(db, &old)
}

/// The profile of login `id`, deleted or not; empty when it has none. Another portal of the
/// provider may have a key of its own (`advanzia:<portal>`).
pub(crate) fn profile_of(db: &Connection, id: i64) -> CoreResult<String> {
    // only the name: another field the app cannot read must not hide it
    #[derive(Deserialize)]
    struct Named {
        profile_id: String,
    }
    let raw: Option<SecretJson> = db
        .query_row(
            "SELECT state_json FROM bank_connections
              WHERE id=?1 AND (connector='advanzia' OR connector LIKE 'advanzia:%')",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(raw
        .and_then(|raw| raw.decode::<Named>().ok())
        .map(|state| state.profile_id)
        .unwrap_or_default())
}

/// Whether a live login keeps its browser data and password under `profile`. Looks for the
/// name in the stored text: a state that cannot be decoded still protects what it names.
pub(crate) fn profile_in_use(db: &Connection, profile: &str) -> CoreResult<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM bank_connections
          WHERE (connector='advanzia' OR connector LIKE 'advanzia:%')
            AND deleted_ms IS NULL AND ?1 <> '' AND instr(state_json, ?1) > 0)",
        [profile],
        |r| r.get(0),
    )?)
}

/// Refuses if a banking block covers the login. Asks for the key it is stored under: a block can
/// name the Gebührenfrei portal alone, one of "advanzia" covers both.
fn check_block(db: &Connection, id: i64) -> CoreResult<()> {
    let key: Option<String> = db
        .query_row(
            "SELECT connector FROM bank_connections WHERE id=?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    crate::banking_gate::check_connector(key.as_deref().unwrap_or("advanzia"))
}

fn connection(db: &Connection, id: i64) -> CoreResult<(String, State)> {
    let row: Option<(String, String, SecretJson)> = db.query_row(
        "SELECT connector,display_name,state_json FROM bank_connections WHERE id=?1 AND deleted_ms IS NULL",
        [id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    let Some((kind, name, raw)) = row else {
        return Err(invalid("Bankzugang nicht gefunden."));
    };
    let gebuhrenfrei = kind == ConnectorKind::ADVANZIA_GEBUHRENFREI;
    if kind != "advanzia" && !gebuhrenfrei {
        return Err(invalid("Falscher Bankzugang."));
    }
    let mut state = if raw.is_empty() {
        State::default()
    } else {
        raw.decode()
            .map_err(|_| invalid("Ungültiger Sitzungszustand."))?
    };
    // The connector key decides, also after a merge or rename cleared the state.
    if gebuhrenfrei {
        state.portal = settings::PORTAL_GEBUHRENFREI.into();
    }
    Ok((name, state))
}
fn login_scope(db: &Connection, id: i64) -> CoreResult<String> {
    use sha2::{Digest, Sha256};
    let login: String = db.query_row(
        "SELECT login_name FROM bank_connections WHERE id=?1",
        [id],
        |r| r.get(0),
    )?;
    Ok(hex::encode(Sha256::digest(login.as_bytes())))
}
fn encode_state(state: &State) -> CoreResult<SecretJson> {
    SecretJson::encode(state).map_err(|_| invalid("Ungültiger Sitzungszustand."))
}

fn decode_state(state: Option<&SecretJson>) -> CoreResult<State> {
    state
        .and_then(|s| s.decode().ok())
        .ok_or_else(|| invalid("Ungültiger Sitzungszustand."))
}

/// Runs inside store_fetch's transaction, before any adoption or account selection.
pub(crate) fn prepare_import(db: &Connection, id: i64, data: &mut FetchResult) -> CoreResult<()> {
    let (_, stored) = connection(db, id)?;
    let mut next = decode_state(data.state.as_ref())?;
    if stored.login_scope != login_scope(db, id)?
        || stored.profile_id.is_empty()
        || stored.profile_id != next.profile_id
        || stored
            .bank_account_id
            .as_ref()
            .is_some_and(|a| Some(a) != next.bank_account_id.as_ref())
    {
        return Err(invalid(
            "Die Konto-Zuordnung hat sich geändert. Bitte erneut anmelden.",
        ));
    }
    if settings::portal_or_default(&stored.portal) != settings::portal_or_default(&next.portal) {
        return Err(invalid(
            "Die Konto-Zuordnung hat sich geändert. Bitte erneut anmelden.",
        ));
    }
    if settings::portal_or_default(&next.portal) == settings::PORTAL_TAGESGELD {
        return prepare_tagesgeld_import(db, id, stored, &mut next, data);
    }
    let bank = next
        .bank_account_id
        .as_deref()
        .ok_or_else(|| invalid("Konto-Zuordnung fehlt."))?;
    let (ref_id, legacy) = compatibility::reference(db, id, &stored, bank, next.target_account_id)?;
    if data.accounts.len() != 1 || data.accounts[0].external_ref != ref_id {
        return Err(invalid("Ungültige Konto-Zuordnung."));
    }
    if let Some(target) = next
        .target_account_id
        .filter(|target| Some(*target) != legacy)
    {
        let eligible: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?1 AND connection_id IS NULL AND kind='credit_card' AND currency='EUR' AND deleted_ms IS NULL AND archived_unix IS NULL)", [target], |r| r.get(0))?;
        let existing: i64 = db.query_row(
            "SELECT count(*) FROM accounts
              WHERE connection_id=?1 AND (deleted_ms IS NULL OR external_ref=?2)",
            params![id, ref_id],
            |r| r.get(0),
        )?;
        if !eligible || existing != 0 {
            return Err(invalid(
                "Nur ein unverbundenes aktives EUR-Kreditkartenkonto darf zugeordnet werden.",
            ));
        }
        db.execute(
            "UPDATE accounts SET connection_id=?1,external_ref=?2 WHERE id=?3",
            params![id, ref_id, target],
        )?;
    }
    // Re-adding a login can reuse a connection with deleted accounts. A
    // different deleted reference must not block the newly verified card.
    let conflict: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts
                        WHERE connection_id=?1 AND deleted_ms IS NULL AND external_ref<>?2)",
        params![id, ref_id],
        |r| r.get(0),
    )?;
    if conflict {
        return Err(invalid(
            "Das Advanzia-Konto ist einem anderen Bankkonto zugeordnet. Bitte die Kontozuordnung prüfen; es wurden keine Daten verändert.",
        ));
    }
    compatibility::prepare_ids(db, id, data, &next.import_aliases, legacy.is_some())?;
    next.settled_posts = stored.settled_posts;
    next.target_account_id = None;
    next.import_aliases.clear();
    data.state = Some(encode_state(&next)?);
    Ok(())
}

/// The overnight savings portal has no legacy card identities. Its IBAN is the
/// stable bank reference; an explicitly chosen target must be an unconnected
/// EUR savings account.
fn prepare_tagesgeld_import(
    db: &Connection,
    id: i64,
    stored: State,
    next: &mut State,
    data: &mut FetchResult,
) -> CoreResult<()> {
    let bank = next
        .bank_account_id
        .as_deref()
        .ok_or_else(|| invalid("Konto-Zuordnung fehlt."))?;
    let bank = tagesgeld::normalize_account(bank)?;
    let ref_id = tagesgeld::account_ref(&bank);
    if data.accounts.len() != 1 || data.accounts[0].external_ref != ref_id {
        return Err(invalid("Ungültige Konto-Zuordnung."));
    }
    if let Some(target) = next.target_account_id {
        let eligible: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE id=?1 AND connection_id IS NULL
                            AND kind='savings' AND currency='EUR'
                            AND deleted_ms IS NULL AND archived_unix IS NULL)",
            [target],
            |r| r.get(0),
        )?;
        let existing: i64 = db.query_row(
            "SELECT count(*) FROM accounts
              WHERE connection_id=?1 AND (deleted_ms IS NULL OR external_ref=?2)",
            params![id, ref_id],
            |r| r.get(0),
        )?;
        if !eligible || existing != 0 {
            return Err(invalid(
                "Nur ein unverbundenes aktives EUR-Tagesgeldkonto darf zugeordnet werden.",
            ));
        }
        db.execute(
            "UPDATE accounts SET connection_id=?1,external_ref=?2 WHERE id=?3",
            params![id, ref_id, target],
        )?;
    }
    let conflict: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts
                        WHERE connection_id=?1 AND deleted_ms IS NULL AND external_ref<>?2)",
        params![id, ref_id],
        |r| r.get(0),
    )?;
    if conflict {
        return Err(invalid(
            "Das Advanzia-Tagesgeldkonto ist einem anderen Bankkonto zugeordnet. Bitte die Kontozuordnung prüfen; es wurden keine Daten verändert.",
        ));
    }
    next.target_account_id = None;
    next.import_aliases.clear();
    next.settled_posts = stored.settled_posts;
    data.state = Some(encode_state(next)?);
    Ok(())
}

#[uniffi::export]
impl Vault {
    /// Read-only check for the account refresh control. Opening the control must
    /// not create or change an Advanzia login profile.
    pub fn advanzia_has_saved_card(&self, connection_id: i64) -> CoreResult<bool> {
        let db = self.db()?;
        let (_, state) = connection(&db, connection_id)?;
        Ok(
            settings::portal_or_default(&state.portal) != settings::PORTAL_TAGESGELD
                && !state.profile_id.is_empty()
                && state.bank_account_id.is_some()
                && state.login_scope == login_scope(&db, connection_id)?,
        )
    }

    /// The app has just written a password under `profile_id`. If its login was deleted
    /// meanwhile, the profile goes (back) on the list of what the app removes; true then.
    pub fn advanzia_password_written(&self, profile_id: String) -> CoreResult<bool> {
        // no profile, so nothing a deleted login could have left behind
        if profile_id.is_empty() {
            return Ok(false);
        }
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        if profile_in_use(&tx, &profile_id)? {
            return Ok(false);
        }
        Vault::add_portal_store_removal(&tx, &profile_id)?;
        tx.commit()?;
        Ok(true)
    }

    /// Initializes only a random namespace in the encrypted vault. No bank access.
    pub fn advanzia_profile(&self, connection_id: i64) -> CoreResult<AdvanziaProfile> {
        let db = self.db()?;
        let (_, mut state) = connection(&db, connection_id)?;
        if state.profile_id.is_empty() || state.login_scope != login_scope(&db, connection_id)? {
            let tx = db.unchecked_transaction()?;
            store_with_new_profile(&tx, connection_id, &mut state)?;
            tx.commit()?;
        }
        let portal = settings::portal_or_default(&state.portal).to_string();
        let has_account = if portal == settings::PORTAL_TAGESGELD {
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM accounts
                                WHERE connection_id=?1 AND kind='savings'
                                  AND (deleted_ms IS NULL OR external_ref LIKE 'advanzia-tagesgeld:%'))",
                [connection_id],
                |r| r.get(0),
            )?
        } else {
            db.query_row(
                // Canonical references can be revived by store_fetch after re-adding
                // the login. Deleted legacy references do not identify a bank card.
                "SELECT EXISTS(SELECT 1 FROM accounts
                                WHERE connection_id=?1 AND (deleted_ms IS NULL OR external_ref LIKE 'advanzia:%'))",
                [connection_id],
                |r| r.get(0),
            )?
        };
        let legacy = if portal == settings::PORTAL_TAGESGELD {
            None
        } else {
            compatibility::legacy_account(&db, connection_id)?
        };
        let awaiting_confirmation = legacy.is_some() && state.bank_account_id.is_none();
        Ok(AdvanziaProfile {
            profile_id: state.profile_id,
            bank_account_id: state.bank_account_id,
            has_account: has_account && !awaiting_confirmation,
            auth_method: if state.auth_method.is_empty() {
                settings::default_method()
            } else {
                state.auth_method
            },
            portal,
            legacy_account_id: legacy.map(|(id, _)| id),
        })
    }

    /// The browser's last body is the freshly requested current snapshot. Older
    /// bodies contribute posted history only. The balance is required. The
    /// amount payload accepts older scalar balances and projected card details.
    pub fn import_advanzia_capture(
        self: Arc<Self>,
        connection_id: i64,
        bank_account_id: String,
        profile_id: String,
        json_bodies: Vec<String>,
        balance_json_number: String,
        target_account_id: Option<i64>,
    ) -> CoreResult<SyncSummary> {
        check_block(&*self.db()?, connection_id)?;
        let bank_id = uuid(&bank_account_id)?;
        let entries = parse_captures(&json_bodies)?;
        let amounts = parse_card_amounts(&balance_json_number)?;
        let (name, mut state, reference) = {
            let db = self.db()?;
            let (name, state) = connection(&db, connection_id)?;
            let (reference, _) =
                compatibility::reference(&db, connection_id, &state, &bank_id, target_account_id)?;
            (name, state, reference)
        };
        if state.profile_id.is_empty() || state.profile_id != profile_id {
            return Err(invalid("Bitte das Bankfenster erneut öffnen."));
        }
        state.bank_account_id = Some(bank_id.clone());
        state.target_account_id = target_account_id;
        state.import_aliases = entries
            .iter()
            .map(|e| (e.id.clone(), e.legacy_id.clone()))
            .collect();
        let out = FetchResult {
            accounts: vec![RemoteAccount {
                external_ref: reference.clone(),
                name,
                owner: String::new(),
                iban: String::new(),
                account_number: String::new(),
                currency: "EUR".into(),
                kind: AccountKind::CreditCard,
                balance_cents: amounts.balance,
                balance_date: super::today(),
            }],
            transactions: entries.into_iter().map(|e| e.remote(&reference)).collect(),
            credit_limits: amounts
                .credit_limit
                .into_iter()
                .map(|c| (reference.clone(), c))
                .collect(),
            available_credits: amounts
                .available_credit
                .into_iter()
                .map(|c| (reference.clone(), c))
                .collect(),
            balances_reported: vec![reference],
            state: Some(encode_state(&state)?),
            // Only the fresh last response contributes the complete open-hold inventory.
            hold_prefix: Some(HOLD_PREFIX.into()),
            ..Default::default()
        };
        super::store_fetch(&self, ConnectorKind::Advanzia, connection_id, out)
    }

    /// Imports the overnight savings portal (`mein.advanziakonto.com`). The
    /// details and transaction bodies are the portal's own JSON; the IBAN is
    /// the stable account reference and the target, if any, is an unconnected
    /// EUR savings account.
    pub fn import_advanzia_tagesgeld_capture(
        self: Arc<Self>,
        connection_id: i64,
        bank_account_id: String,
        profile_id: String,
        details_json: String,
        transactions_json: String,
        target_account_id: Option<i64>,
    ) -> CoreResult<SyncSummary> {
        check_block(&*self.db()?, connection_id)?;
        let capture = tagesgeld::parse(&details_json, &transactions_json, &bank_account_id)?;
        let (name, mut state) = {
            let db = self.db()?;
            let (name, state) = connection(&db, connection_id)?;
            (name, state)
        };
        if state.profile_id.is_empty()
            || state.profile_id != profile_id
            || settings::portal_or_default(&state.portal) != settings::PORTAL_TAGESGELD
        {
            return Err(invalid("Bitte das Bankfenster erneut öffnen."));
        }
        state.bank_account_id = Some(capture.iban.clone());
        state.target_account_id = target_account_id;
        let reference = tagesgeld::account_ref(&capture.iban);
        let out = FetchResult {
            accounts: vec![RemoteAccount {
                external_ref: reference.clone(),
                name: if name.trim().is_empty() {
                    "Advanzia Tagesgeld".into()
                } else {
                    name
                },
                owner: capture.owner,
                iban: capture.iban,
                account_number: capture.account_number,
                currency: "EUR".into(),
                kind: AccountKind::Savings,
                balance_cents: capture.balance_cents,
                balance_date: super::today(),
            }],
            transactions: capture
                .transactions
                .into_iter()
                .map(|e| e.remote(&reference))
                .collect(),
            balances_reported: vec![reference],
            state: Some(encode_state(&state)?),
            ..Default::default()
        };
        super::store_fetch(&self, ConnectorKind::Advanzia, connection_id, out)
    }

    /// Returns the active holds from the latest successful current snapshot.
    pub fn advanzia_open_holds(
        &self,
        connection_id: i64,
    ) -> CoreResult<Vec<crate::importers::portal_import::PortalHold>> {
        let db = self.db()?;
        connection(&db, connection_id)?;
        let mut q = db.prepare("SELECT t.id,t.booking_date,t.amount_cents,t.counterparty FROM transactions t JOIN accounts a ON a.id=t.account_id WHERE a.connection_id=?1 AND a.deleted_ms IS NULL AND t.deleted_ms IS NULL AND (t.external_id LIKE 'pending-hold-portal-advanzia-%' OR t.external_id LIKE 'advanzia-hold-%') ORDER BY t.booking_date,t.id")?;
        let rows = q.query_map([connection_id], |r| {
            Ok(crate::importers::portal_import::PortalHold {
                id: r.get(0)?,
                booking_date: r.get(1)?,
                amount_cents: r.get(2)?,
                counterparty: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    pub fn discard_advanzia_hold(&self, connection_id: i64, booking_id: i64) -> CoreResult<()> {
        let db = self.db()?;
        connection(&db, connection_id)?;
        let eligible: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM transactions t JOIN accounts a ON a.id=t.account_id WHERE a.connection_id=?1 AND a.deleted_ms IS NULL AND a.archived_unix IS NULL AND t.id=?2 AND t.deleted_ms IS NULL AND (t.external_id LIKE 'pending-hold-portal-advanzia-%' OR t.external_id LIKE 'advanzia-hold-%') AND NOT EXISTS(SELECT 1 FROM booking_documents WHERE booking_id=t.id) AND NOT EXISTS(SELECT 1 FROM document_links WHERE booking_id=t.id AND deleted_ms IS NULL) AND NOT EXISTS(SELECT 1 FROM transaction_splits WHERE transaction_id=t.id))",params![connection_id,booking_id],|r|r.get(0))?;
        if !eligible {
            return Err(invalid("Diese Vormerkung darf nicht verworfen werden."));
        }
        crate::sync_merge::soft_delete_booking(&db, booking_id)
    }
}
