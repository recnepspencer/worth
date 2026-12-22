use super::{
    ledger::{ended, Ledger},
    program::IdentityStore,
    records::{key, Family},
};
use crate::{Error, TokenClaims};
use std::fmt;
use worth_query_host::{Home, PrincipalId, PrincipalStatus, Timestamp};

/// Whether a session family still admits its tokens, read from the
/// identity home's committed state on every ask.
///
/// It keeps nothing of its own, so an end committed through any handle on
/// the same home is seen by the next ask.
#[derive(Clone)]
pub struct RevocationView {
    home: Home<IdentityStore>,
    service: PrincipalId,
}

impl RevocationView {
    pub(crate) fn new(home: Home<IdentityStore>, service: PrincipalId) -> Self {
        Self { home, service }
    }

    /// Whether family `family_id` admits tokens at `now`: not ended, its
    /// refresh lifetime not over, its subject active. A family the view
    /// cannot read does not.
    pub fn is_active(&self, family_id: &[u8; 16], now: Timestamp) -> bool {
        self.admits(Login::Family(*family_id), now).unwrap_or(false)
    }

    pub(crate) fn admits(&self, login: Login<'_>, now: Timestamp) -> Result<bool, Error> {
        login.stands(&mut self.home.session(self.service)?, now, |_, key| {
            Ok(self.home.governance().find_principal(key)?.1)
        })
    }
}

/// A family standing probe, or admission of a verified token of that family.
pub(crate) enum Login<'a> {
    Family([u8; 16]),
    Bearer(&'a TokenClaims),
}

impl Login<'_> {
    pub(super) fn stands<L: Ledger>(
        self,
        ledger: &mut L,
        now: Timestamp,
        status: impl Fn(&mut L, &[u8]) -> Result<PrincipalStatus, Error>,
    ) -> Result<bool, Error> {
        let id = match self {
            Self::Family(id) => id,
            Self::Bearer(claims) => claims.session_id,
        };
        let Some(family) = ledger.read::<Family>(&key(&id)?)? else {
            return Ok(false);
        };
        let subject = family.subject.as_bytes();
        if now >= family.refresh_expires_at
            || ended(ledger, &family)?
            || status(ledger, subject)? != PrincipalStatus::Active
        {
            return Ok(false);
        }
        let Self::Bearer(claims) = self else {
            return Ok(true);
        };
        // Delegated tokens have a separate holder. Sign-outs still belong
        // to the family subject, and both principals must remain active.
        Ok(claims.signed_out_by() == subject
            && claims.sign_outs == family.logout
            && (claims.principal_key.as_ref() == subject
                || status(ledger, &claims.principal_key)? == PrincipalStatus::Active))
    }
}

impl fmt::Debug for RevocationView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RevocationView").finish_non_exhaustive()
    }
}
