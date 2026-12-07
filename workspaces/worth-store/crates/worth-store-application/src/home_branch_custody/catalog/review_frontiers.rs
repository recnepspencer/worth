//! Bind a Store-owned frontier to the review record while custody is locked.
use super::super::import_vocabulary::HomeReviewImport;
use super::*;
use worth_runtime_world::facade::{LeaseState, PinId};

impl HomeBranchCustody {
    /// Open a review and pin the history it reads, until it settles or is
    /// cancelled.
    pub fn open_review(
        &self,
        request: &ExecutionRequest<'_, '_>,
        opening: HomeReviewOpening,
    ) -> Result<HomeReviewId, Denial> {
        self.open_pinned(request, |frontier_pin| CustodyRecord::ReviewOpened {
            opening,
            frontier_pin,
        })
    }

    /// Record an imported review, the archive it came from and the audit of its
    /// import in one frame, with the pin of the history it reads: a Home holds
    /// all of them or none. It already holds both branches the review names.
    pub fn open_imported_review(
        &self,
        request: &ExecutionRequest<'_, '_>,
        opening: HomeReviewOpening,
        (import, audit): (HomeReviewImport, HomeBranchAudit),
    ) -> Result<HomeReviewId, Denial> {
        self.open_pinned(request, |frontier_pin| CustodyRecord::ReviewImported {
            opening,
            frontier_pin,
            import,
            audit,
        })
    }

    /// Pin the settled candidate and replace the draft digest in one review CAS.
    pub fn bind_review_candidate(
        &self,
        request: &ExecutionRequest<'_, '_>,
        (review, revision): (HomeReviewId, u64),
        (review_branch, review_branch_head, branch_revision): (u64, u64, u64),
        digest: [u8; 32],
    ) -> Result<(), Denial> {
        self.write_pinned(
            request,
            |_| None,
            |frontier_pin| {
                (
                    CustodyRecord::ReviewMaterialized {
                        review,
                        revision,
                        candidate: super::super::HomeReviewCandidate {
                            review_branch,
                            review_branch_head,
                            branch_revision,
                            frontier_pin,
                        },
                        digest,
                    },
                    (),
                )
            },
        )
        .map(drop)
    }

    /// Resolve any pending custody write before a review operation takes effects.
    pub fn current_review(
        &self,
        request: &ExecutionRequest<'_, '_>,
        review: HomeReviewId,
    ) -> Result<HomeReviewEntry, Denial> {
        let mut slot = self.state();
        let state = slot.as_mut().ok_or(Denial::OwnerUnavailable)?;
        self.settle_unresolved(request, state)?;
        state.ledger.review(review).cloned()
    }

    fn open_pinned(
        &self,
        request: &ExecutionRequest<'_, '_>,
        record: impl FnOnce(PinId) -> CustodyRecord,
    ) -> Result<HomeReviewId, Denial> {
        self.write_pinned(request, |_| None, |pin| (record(pin), ()))
            .map(|(position, ())| HomeReviewId(position))
    }

    /// Capture a whole-frontier pin and write the record naming it, unless
    /// `existing` answers from the ledger first. A pin whose record did not
    /// certainly write is released; reopening expires one of unknown fate.
    pub(in super::super) fn write_pinned<T>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        existing: impl FnOnce(&CustodyLedger) -> Option<T>,
        record: impl FnOnce(PinId) -> (CustodyRecord, T),
    ) -> Result<(u64, T), Denial> {
        let mut slot = self.state();
        let state = slot.as_mut().ok_or(Denial::OwnerUnavailable)?;
        self.settle_unresolved(request, state)?;
        if let Some(found) = existing(&state.ledger) {
            return Ok((state.ledger.position(), found));
        }
        let frontier_pin = self.capture_review_frontier().map_err(Denial::Frontier)?;
        let (record, value) = record(frontier_pin);
        let outcome = state
            .ledger
            .check(&record)
            .and_then(|()| self.write(request, state, record));
        if outcome.is_err() && state.unresolved.is_none() {
            state.review_pin_releases.insert(frontier_pin);
            self.drain_review_frontiers(state);
        }
        drop(slot);
        self.recorded.notify_all();
        outcome.map(|position| (position, value))
    }

    /// Require every live review's frontier and release the others before
    /// readmission makes review handles available again.
    pub fn readmit_review_frontiers(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        if self.journal.is_none() {
            return Ok(());
        }
        let mut slot = self.state();
        let state = slot.as_mut().ok_or(Denial::OwnerUnavailable)?;
        self.settle_unresolved(request, state)?;
        let installed: BTreeSet<_> = self
            .installed_review_frontiers()
            .map_err(Denial::Frontier)?
            .into_iter()
            .collect();
        let live = &state.ledger.active_frontier_pins();
        for &pin in live {
            if !installed.contains(&pin) {
                return Err(Denial::Malformed);
            }
            self.validate_review_frontier(pin)
                .map_err(Denial::Frontier)?;
        }
        for &pin in installed.difference(live) {
            match self.expire_review_frontier(pin).map_err(Denial::Frontier)? {
                LeaseState::Expired => {
                    state.review_pin_releases.remove(&pin);
                }
                _ => {
                    state.review_pin_releases.insert(pin);
                }
            }
        }
        Ok(())
    }

    pub(super) fn drain_review_frontiers(&self, state: &mut CustodyState) {
        state
            .review_pin_releases
            .retain(|&pin| !matches!(self.expire_review_frontier(pin), Ok(LeaseState::Expired)));
    }
}
