//! The principals whose standing the identity home has set: the ones a
//! newly bound application must learn the standing of. They are a list of
//! home records, so the list outlives every close and reopen of either
//! home, and a binding made after a change still sees it.
use super::{
    ledger::{Ledger, Writer},
    program::IdentityStore,
    records::{bytes, key, StandingEntry, StandingRoster},
    subjects::standing,
    IdentityHome,
};
use crate::Error;
use worth_query_host::{GovernanceTx, PrincipalStatus, StandingBinding, Value};

const SLOT: u64 = 0;
const HEAD: [Value; 1] = [Value::UInt(SLOT)];

/// The most standings one application transaction publishes.
const BATCH: usize = 256;

/// Enlists `principal_key` in this attempt, once. The attempt reads its
/// entry and the head it links to, so two attempts enlisting at once
/// conflict and the second runs again on the list the first left.
pub(super) fn enlist(
    g: &mut GovernanceTx<'_, IdentityStore>,
    principal_key: &[u8],
) -> Result<(), Error> {
    if g.read::<StandingEntry>(&key(principal_key)?)?.is_some() {
        return Ok(());
    }
    let head = g.read::<StandingRoster>(&HEAD)?;
    g.put(StandingEntry {
        principal: bytes(principal_key)?,
        next: head.map(|head| head.first),
    })?;
    g.put(StandingRoster {
        slot: SLOT,
        first: bytes(principal_key)?,
    })
    .map_err(Error::from)
}

impl IdentityHome {
    /// Every enlisted principal's key and whether it stands active, read in
    /// one governance attempt, so a standing change committed meanwhile
    /// reruns the walk. Read it holding the applications lock, which every
    /// standing change that reaches applications holds while it commits.
    fn roster(&self) -> Result<Vec<(Box<[u8]>, bool)>, Error> {
        self.0.home.govern(|g| {
            let mut next = g.read::<StandingRoster>(&HEAD)?.map(|h| h.first);
            let mut standings = Vec::new();
            while let Some(principal) = next {
                let principal = principal.as_bytes();
                let entry = g.read::<StandingEntry>(&key(principal)?)?;
                let (_, status) = standing(g, principal)?;
                standings.push((principal.into(), status == PrincipalStatus::Active));
                next = entry.ok_or(Error::InvalidConfig)?.next;
            }
            Ok(standings)
        })
    }

    /// Brings `app` to every enlisted principal's standing: one that was
    /// deactivated while `app` was closed is suspended there, its pending
    /// approvals discarded, and one reactivated has the provider's veto
    /// lifted. Each publish is idempotent, so binding again changes
    /// nothing. Call it holding the applications lock.
    pub(super) fn catch_up(&self, app: &StandingBinding) -> Result<(), Error> {
        for batch in self.roster()?.chunks(BATCH) {
            app.set_standings(batch.iter().map(|(key, active)| (&**key, *active)))?;
        }
        Ok(())
    }
}
