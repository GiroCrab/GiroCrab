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

    /// Chooses the portal before the first capture. Once an account is bound,
    /// changing it would orphan that account, so it is refused.
    pub fn set_advanzia_portal(&self, connection_id: i64, portal: String) -> CoreResult<()> {
        if !valid_portal(&portal) {
            return Err(invalid("Ungültiges Portal."));
        }
        let db = self.db()?;
        let (_, mut state) = connection(&db, connection_id)?;
        if portal_or_default(&state.portal) == portal {
            state.portal = portal;
            return Ok(());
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
        state.profile_id = uuid::Uuid::new_v4().to_string();
        state.bank_account_id = None;
        store_state(&db, connection_id, &encode_state(&state)?)?;
        Ok(())
    }
}
