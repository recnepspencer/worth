use super::{
    ledger::{ended, read_family, NonceReader, RecordReader},
    program::IdentityStore,
    records::{Counter, Family, GovCounter, WorkloadFamily},
};
use crate::{Error, TokenClaims};
use std::fmt;
use worth_query_decl::{EntityId, Timestamp};
use worth_query_host::{Home, PrincipalStatus};
use worth_query_ops::OpsHome;

/// Whether a session family still admits its tokens, read from the
/// identity home's committed state on every ask.
///
/// It keeps nothing of its own, so an end committed through any handle on
/// the same home is seen by the next ask.
#[derive(Clone)]
pub struct RevocationView {
    home: Home<IdentityStore>,
    service: EntityId,
}

impl RevocationView {
    pub(crate) fn new(home: Home<IdentityStore>, service: EntityId) -> Self {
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
            let (_, status) = OpsHome::new(&self.home).governance().find_principal(key)?;
            Ok(status == PrincipalStatus::Active)
        })
    }
}

/// What asks whether a sign-in stands: a family's id, a family already
/// read, or a verified token of one.
pub(crate) enum Login<'a> {
    Family([u8; 16]),
    Held(&'a Family),
    Bearer(&'a TokenClaims),
}

impl Login<'_> {
    /// Whether the sign-in stands at `now`: its family's lifetime not
    /// over, the family not ended, and its subject `active`. The one place
    /// that decides it for cookies, workloads, delegations and tokens.
    /// `active` may refuse with a reason of its own.
    pub(super) fn stands<L>(
        self,
        ledger: &mut L,
        now: Timestamp,
        active: impl Fn(&mut L, &[u8]) -> Result<bool, Error>,
    ) -> Result<bool, Error>
    where
        L: RecordReader<Family>
            + RecordReader<WorkloadFamily>
            + RecordReader<Counter>
            + RecordReader<GovCounter>
            + NonceReader,
    {
        let (id, claims) = match self {
            Self::Held(family) => return family_stands(ledger, family, now, active),
            Self::Family(id) => (id, None),
            Self::Bearer(claims) => (claims.session_id, Some(claims)),
        };
        let Some(family) = read_family(ledger, &id)? else {
            return Ok(false);
        };
        if !family_stands(ledger, &family, now, &active)? {
            return Ok(false);
        }
        let Some(claims) = claims else {
            return Ok(true);
        };
        let subject = family.subject.as_bytes();
        // Delegated tokens have a separate holder. Sign-outs still belong
        // to the family subject, and both principals must remain active.
        Ok(claims.signed_out_by() == subject
            && claims.sign_outs == family.logout
            && (claims.principal_key.as_ref() == subject || active(ledger, &claims.principal_key)?))
    }
}

fn family_stands<L>(
    ledger: &mut L,
    family: &Family,
    now: Timestamp,
    active: impl Fn(&mut L, &[u8]) -> Result<bool, Error>,
) -> Result<bool, Error>
where
    L: RecordReader<Counter> + RecordReader<GovCounter> + NonceReader,
{
    Ok(now < family.refresh_expires_at
        && !ended(ledger, family)?
        && active(ledger, family.subject.as_bytes())?)
}

impl fmt::Debug for RevocationView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RevocationView").finish_non_exhaustive()
    }
}
