use super::{
    ledger::{ended, Ledger},
    records::{key, Family, Identity},
};
use crate::Error;
use std::fmt;
use worth_query_host::{Home, PrincipalId, PrincipalStatus, Timestamp};

/// Whether a session family still admits its tokens, read from the
/// identity home's committed state on every ask.
///
/// It keeps nothing of its own, so an end committed through any handle on
/// the same home is seen by the next ask.
#[derive(Clone)]
pub struct RevocationView {
    home: Home<Identity>,
    service: PrincipalId,
}

impl RevocationView {
    pub(crate) fn new(home: Home<Identity>, service: PrincipalId) -> Self {
        Self { home, service }
    }

    /// Whether family `family_id` admits tokens at `now`: not ended, its
    /// refresh lifetime not over, its subject active. A family the view
    /// cannot read does not.
    pub fn is_active(&self, family_id: &[u8; 16], now: Timestamp) -> bool {
        self.admits(*family_id, now).unwrap_or(false)
    }

    pub(crate) fn admits(&self, family_id: [u8; 16], now: Timestamp) -> Result<bool, Error> {
        let mut session = self.home.session(self.service)?;
        let Some(family) = session.read::<Family>(&key(&family_id)?)? else {
            return Ok(false);
        };
        if now >= family.refresh_expires_at || ended(&mut session, &family)? {
            return Ok(false);
        }
        let (_, status) = self
            .home
            .governance()
            .find_principal(family.subject.as_bytes())?;
        Ok(status == PrincipalStatus::Active)
    }
}

impl fmt::Debug for RevocationView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RevocationView").finish_non_exhaustive()
    }
}
