//! Observe the recorded inventory or page its currently active leases.
use std::num::NonZeroUsize;

use super::super::HomeForkPhase;
use super::{Denial, HomeForkCatalog, HomeForkEntry, LeaseState};

impl HomeForkCatalog {
    pub fn entries(&self) -> Result<Vec<HomeForkEntry>, Denial> {
        self.read(|ledger| Ok(ledger.entries()))
    }

    /// A bounded page of published forks that still admit lease use at `now`.
    /// Retired names are absent from the live index. This read never expires pins.
    pub fn active_page(
        &self,
        after: Option<&str>,
        limit: NonZeroUsize,
        now: u64,
    ) -> Result<(Vec<HomeForkEntry>, bool), Denial> {
        let retention = self.retention()?;
        self.read(|ledger| {
            let mut active = ledger.live_entries_after(after).filter(|entry| {
                entry.phase == HomeForkPhase::Published
                    && entry
                        .manifest
                        .lease_ends_unix_nanos
                        .is_none_or(|ends| now < ends)
                    && entry
                        .pin
                        .is_some_and(|pin| retention.state(pin) == LeaseState::Active)
            });
            let page = active.by_ref().take(limit.get()).cloned().collect();
            Ok((page, active.next().is_some()))
        })
    }
}
