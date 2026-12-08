//! Opening and advancing the custody of a review.
use super::*;
use crate::application_home::home_branch_custody::{HomeReviewImport, HomeReviewOpening};
use std::sync::Arc;

impl CustodyLedger {
    pub(super) fn open_review(
        &mut self,
        id: HomeReviewId,
        opening: HomeReviewOpening,
        frontier_pin: PinId,
    ) -> &mut HomeReviewEntry {
        self.review_pins.insert(frontier_pin);
        self.requests.insert(opening.request_key, id);
        let phase = match opening.sealed {
            Some(_) => Phase::Proposed,
            None => Phase::Open,
        };
        let entry = HomeReviewEntry {
            id,
            phase,
            revision: 0,
            resolutions: BTreeMap::new(),
            digest: opening.sealed,
            candidate: None,
            authors: BTreeSet::from([opening.proposer.clone()]),
            settlement: None,
            opening: Arc::new(opening),
            frontier_pin,
        };
        self.reviews.entry(id).insert_entry(entry).into_mut()
    }

    /// An imported review is proposed as its archive sealed it.
    pub(super) fn import_review(
        &mut self,
        review: HomeReviewId,
        (opening, frontier_pin): (HomeReviewOpening, PinId),
        import: HomeReviewImport,
    ) {
        let entry = self.open_review(review, opening, frontier_pin);
        entry.phase = Phase::Proposed;
        entry.digest = Some(import.digest);
        entry.resolutions = import.resolutions.iter().cloned().collect();
        self.imports.push(HomeImportedReview { review, import });
    }

    pub(super) fn advance(
        &mut self,
        review: HomeReviewId,
        phase: Option<Phase>,
    ) -> Result<&mut HomeReviewEntry, Denial> {
        let entry = self.reviews.get_mut(&review).ok_or(Denial::ReviewUnknown)?;
        let (revision, entered) =
            super::super::session_state::advance_cas(entry.revision, entry.phase, phase)
                .ok_or(Denial::Malformed)?;
        if matches!(entered, Phase::Settled | Phase::Cancelled) {
            self.review_pins.remove(&entry.frontier_pin);
            if let Some(candidate) = entry.candidate {
                self.review_pins.remove(&candidate.frontier_pin);
            }
        }
        entry.revision = revision;
        entry.phase = entered;
        Ok(entry)
    }
}
