//! Observe the recorded inventory or page its currently active leases.
use std::num::NonZeroUsize;
use worth_execution::{ExecutionRequest, WorkCeilingDenial};
use worth_runtime_world::facade::{PinId, RuntimeWorldRetentionPort};

use super::super::HomeForkPhase;
use super::{Denial, HomeForkCatalog, HomeForkEntry, HomeForkRetention, LeaseState};

impl HomeForkCatalog {
    pub fn entries(&self) -> Result<Vec<HomeForkEntry>, Denial> {
        self.read(|ledger| Ok(ledger.entries()))
    }

    /// A page of published forks that still admit lease use at `now`.
    /// Retired names are absent from the live index. This read never expires pins.
    /// The request governs each candidate examined, including lookahead.
    pub fn active_page(
        &self,
        request: &ExecutionRequest<'_, '_>,
        after: Option<&str>,
        limit: NonZeroUsize,
        now: u64,
    ) -> Result<(Vec<HomeForkEntry>, bool), Denial> {
        let retention = self.retention()?;
        let (page, _) = request
            .run_native_with_checkpoint(|context| {
                self.read(|ledger| {
                    let mut page = Vec::new();
                    for entry in ledger.live_entries_after(after) {
                        if context.has_accounting() {
                            context.checkpoint(1)
                        } else {
                            context.poll()
                        }
                        .map_err(|stop| Denial::Execution(WorkCeilingDenial::Stopped(stop)))?;
                        if entry.phase != HomeForkPhase::Published
                            || entry
                                .manifest
                                .lease_ends_unix_nanos
                                .is_some_and(|ends| now >= ends)
                        {
                            continue;
                        }
                        if let Some(pin) = entry.pin
                            && retention.listing_state(pin)? == Some(LeaseState::Active)
                        {
                            if page.len() == limit.get() {
                                return Ok((page, true));
                            }
                            page.push(entry.clone());
                        }
                    }
                    Ok((page, false))
                })
            })
            .map_err(Denial::Execution)?;
        page
    }
}

impl HomeForkRetention {
    fn listing_state(&self, pin: PinId) -> Result<Option<LeaseState>, Denial> {
        match self {
            Self::Directory(owner) => Ok(owner.read_lease_state(pin)?),
            Self::Memory(owner) => Ok(owner.lease_state(pin)),
        }
    }
}
