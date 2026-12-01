//! Bind a Store-owned frontier to the review record while custody is locked.
use super::*;
use worth_runtime_world::facade::LeaseState;

impl HomeBranchCustody {
    pub fn open_review(
        &self,
        request: &ExecutionRequest<'_, '_>,
        mut opening: HomeReviewOpening,
    ) -> Result<HomeReviewId, Denial> {
        if opening.frontier_pin.is_some() {
            return Err(Denial::Malformed);
        }
        self.record_review_frontier(request, |pin| {
            opening.frontier_pin = Some(pin);
            CustodyRecord::ReviewOpened(opening)
        })
        .map(HomeReviewId)
    }

    /// Validate surviving custody, release terminal pins and bind legacy reviews
    /// before readmission makes review handles available again.
    pub fn readmit_review_frontiers(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        if self.journal.is_none() {
            return Ok(());
        }
        let legacy = {
            let mut slot = self.state();
            let state = slot.as_mut().ok_or(Denial::OwnerUnavailable)?;
            self.settle_unresolved(request, state)?;
            let installed: BTreeSet<_> = self
                .installed_review_frontiers()
                .map_err(Denial::Frontier)?
                .into_iter()
                .collect();
            let live = state.ledger.active_review_pins();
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
            state
                .ledger
                .unpinned_active_reviews()
                .collect::<BTreeSet<_>>()
        };
        for review in legacy {
            self.record_review_frontier(request, |pin| CustodyRecord::ReviewFrontierPinned {
                review,
                pin,
            })?;
        }
        Ok(())
    }

    fn record_review_frontier(
        &self,
        request: &ExecutionRequest<'_, '_>,
        with_frontier: impl FnOnce(PinId) -> CustodyRecord,
    ) -> Result<u64, Denial> {
        let mut slot = self.state();
        let state = slot.as_mut().ok_or(Denial::OwnerUnavailable)?;
        self.settle_unresolved(request, state)?;
        let pin = self.capture_review_frontier().map_err(Denial::Frontier)?;
        let record = with_frontier(pin);
        let outcome = state
            .ledger
            .check(&record)
            .and_then(|()| self.write(request, state, record));
        if outcome.is_err() && state.unresolved.is_none() {
            state.review_pin_releases.insert(pin);
            self.drain_review_frontiers(state);
        }
        drop(slot);
        self.recorded.notify_all();
        outcome
    }

    pub(super) fn drain_review_frontiers(&self, state: &mut CustodyState) {
        state
            .review_pin_releases
            .retain(|&pin| !matches!(self.expire_review_frontier(pin), Ok(LeaseState::Expired)));
    }
}
