//! The principals whose standing the identity home has set: the ones a
//! newly bound application must learn the standing of. They are keyed
//! home records enumerated directly by native prefix scan, so enlistment
//! has zero shared-head contention and catch-up walks in O(N) ordered batches.
use super::{
    ledger::Writer,
    program::IdentityStore,
    records::{bytes, key, StandingEntry},
    subjects::standing,
    IdentityHome,
};
use crate::Error;
use worth_query_host::{GovernanceTx, PrincipalStatus};
use worth_query_ops::{OpsGovernanceTxExt, RecordKey, StandingBinding};

/// The most standings one application transaction publishes.
const BATCH: usize = 256;

/// Enlists `principal_key` in this attempt, idempotently and without any
/// shared head record.
pub(super) fn enlist(
    g: &mut GovernanceTx<'_, IdentityStore>,
    principal_key: &[u8],
) -> Result<(), Error> {
    if g.record::<StandingEntry>(&key(principal_key)?)?.is_some() {
        return Ok(());
    }
    g.put(StandingEntry {
        principal: bytes(principal_key)?,
    })
    .map_err(Error::from)
}

impl IdentityHome {
    /// Every enlisted principal's key and whether it stands active, read in
    /// one governance snapshot via native ordered prefix scan.
    fn roster(&self) -> Result<Vec<(Box<[u8]>, bool)>, Error> {
        self.0.home.govern_read(|g| {
            let mut standings = Vec::new();
            let mut after: Option<RecordKey> = None;
            loop {
                let page = g.scan_records::<StandingEntry>(b"", after.as_ref(), BATCH)?;
                for (_, entry) in page.items {
                    let principal = entry.principal.as_bytes();
                    let (_, status) = standing(g, principal)?;
                    standings.push((principal.into(), status == PrincipalStatus::Active));
                }
                match page.next {
                    Some(cursor) => after = Some(cursor),
                    None => break,
                }
            }
            Ok(standings)
        })
    }

    pub(super) fn apply_roster(
        app: &StandingBinding,
        standings: &[(Box<[u8]>, bool)],
    ) -> Result<bool, Error> {
        for batch in standings.chunks(BATCH) {
            if !app.set_standings(batch.iter().map(|(key, active)| (&**key, *active)))? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Brings `app` to every enlisted principal's standing: one that was
    /// deactivated while `app` was closed is suspended there, its pending
    /// approvals discarded, and one reactivated has the provider's veto
    /// lifted. Each publish is idempotent, so binding again changes
    /// nothing. Call it holding the applications lock.
    pub(super) fn catch_up(&self, app: &StandingBinding) -> Result<(), Error> {
        let standings = self.roster()?;
        let _ = Self::apply_roster(app, &standings)?;
        Ok(())
    }

    /// Reconciles every bound application via idempotent [`Self::catch_up`].
    /// Invoked by the durable `ReconcileStanding` effect driver and probe.
    pub(super) fn reconcile_bound_apps(&self) -> Result<(), Error> {
        let mut apps = self.applications()?;
        let standings = self.roster()?;
        apps.reconcile(|app| Self::apply_roster(app, &standings))
    }
}
