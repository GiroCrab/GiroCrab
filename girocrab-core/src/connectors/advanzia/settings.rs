//! Per-login authentication preference and portal, stored in the encrypted connector state.
use super::*;
pub(super) fn default_method() -> String {
    "sms".into()
}
pub(super) const PORTAL_CARD: &str = "card";
/// Same card portal and API as `card` under the brand's own domain.
pub(super) const PORTAL_GEBUHRENFREI: &str = "gebuhrenfrei";
pub(super) const PORTAL_TAGESGELD: &str = "tagesgeld";
pub(super) fn default_portal() -> String {
    PORTAL_CARD.into()
}
pub(super) fn valid_portal(portal: &str) -> bool {
    matches!(portal, PORTAL_CARD | PORTAL_GEBUHRENFREI | PORTAL_TAGESGELD)
}
pub(super) fn portal_or_default(portal: &str) -> &str {
    if portal.is_empty() {
        PORTAL_CARD
    } else {
        portal
    }
}
#[uniffi::export]
impl Vault {
    pub fn set_advanzia_auth_method(&self, connection_id: i64, method: String) -> CoreResult<()> {
        if !matches!(method.as_str(), "sms" | "app") {
            return Err(invalid("Ungültiges Freigabeverfahren."));
        }
        let db = self.db()?;
        let (_, mut state) = connection(&db, connection_id)?;
        state.auth_method = method;
        store_state(&db, connection_id, &encode_state(&state)?)?;
        Ok(())
    }

    /// Adds a login together with its portal, or returns the existing one with the same
    /// user name at the same portal. Gebührenfrei logins have their own connector key.
    pub fn add_advanzia_connection(&self, login_name: String, portal: String) -> CoreResult<i64> {
        if !valid_portal(&portal) {
            return Err(invalid("Ungültiges Portal."));
        }
        let own_key = portal == PORTAL_GEBUHRENFREI;
        let key = if own_key {
            ConnectorKind::ADVANZIA_GEBUHRENFREI
        } else {
            ConnectorKind::Advanzia.as_str()
        };
        if !crate::demo::is_magic_demo_login(&login_name) {
            crate::banking_gate::check_connector(key)?;
        }
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        let (id, created) = Self::add_bank_connection_keyed(
            &tx,
            ConnectorKind::Advanzia,
            key,
            None,
            String::new(),
            login_name,
        )?;
        if created {
            crate::connectors::history::request_default(&tx, id)?;
        }
        if !own_key {
            choose_portal(&tx, id, portal)?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Chooses between the card and the savings portal before the first capture. Once an
    /// account is bound, changing it would orphan that account, so it is refused. A
    /// Gebührenfrei login is one from the start (`add_advanzia_connection`).
    pub fn set_advanzia_portal(&self, connection_id: i64, portal: String) -> CoreResult<()> {
        let db = self.db()?;
        let tx = db.unchecked_transaction()?;
        choose_portal(&tx, connection_id, portal)?;
        tx.commit()?;
        Ok(())
    }
}

/// Gives Gebührenfrei logins stored under the plain Advanzia key (#4147, first builds with
/// this portal) their own key. Accounts, session, origins and open account choices stay with
/// the login.
pub(crate) fn rekey_gebuhrenfrei(db: &Connection) -> CoreResult<usize> {
    const KEY: &str = ConnectorKind::ADVANZIA_GEBUHRENFREI;
    let tx = db.unchecked_transaction()?;
    let early = tx
        .prepare(
            "SELECT id, sync_key FROM bank_connections
              WHERE connector = 'advanzia' AND deleted_ms IS NULL
                AND CASE WHEN json_valid(state_json)
                         THEN json_extract(state_json, '$.portal') END = ?1",
        )?
        .query_map([PORTAL_GEBUHRENFREI], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<Vec<(i64, Option<String>)>, _>>()?;
    let moved = |old: &str| {
        old.strip_prefix("advanzia|")
            .map(|login| format!("{KEY}|{login}"))
    };
    let moves: Vec<_> = early
        .iter()
        .filter_map(|(_, old)| Some((old.as_deref()?, moved(old.as_deref()?)?)))
        .collect();
    let moves = moves.iter().map(|(old, new)| (*old, new.as_str()));
    crate::connectors::account_selection::move_keys(&tx, moves)?;
    for (id, old) in &early {
        let new = old.as_deref().and_then(moved);
        tx.execute(
            "UPDATE bank_connections SET connector = ?2, sync_key = COALESCE(?3, sync_key) WHERE id = ?1",
            params![id, KEY, new],
        )?;
    }
    tx.commit()?;
    Ok(early.len())
}

/// Caller holds the transaction.
fn choose_portal(db: &Connection, connection_id: i64, portal: String) -> CoreResult<()> {
    let (_, mut state) = connection(db, connection_id)?;
    if portal_or_default(&state.portal) == portal {
        return Ok(());
    }
    if !matches!(portal.as_str(), PORTAL_CARD | PORTAL_TAGESGELD)
        || state.portal == PORTAL_GEBUHRENFREI
    {
        return Err(invalid("Ungültiges Portal."));
    }
    let bound: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE connection_id=?1 AND deleted_ms IS NULL)",
        [connection_id],
        |r| r.get(0),
    )?;
    if bound {
        return Err(invalid(
            "Das Portal lässt sich nicht mehr ändern, solange ein Konto zugeordnet ist.",
        ));
    }
    state.portal = portal;
    // A new portal is a new browser namespace; never reuse the old profile.
    state.bank_account_id = None;
    store_with_new_profile(db, connection_id, &mut state)
}
