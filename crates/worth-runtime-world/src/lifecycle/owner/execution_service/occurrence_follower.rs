//! A plain Relational attempt's occurrence, offered to its canonical commit.
//!
//! The attempt's open is staged, so its open, its canonical commit and its
//! occurrence can share one WAL member. Before the Relational leg publishes,
//! World lends the prepared occurrence to this follower. When the commit is
//! framed the follower finalizes the occurrence over that commit's exact
//! evidence and takes the product movement permit against the expected head;
//! a lost head refuses the commit before any effect. After the leg returns,
//! the occurrence, the permit and the committed evidence go back to the
//! attempt; only a committed member leaves the permit in place, and World then
//! takes the occurrence's real receipt through its ordinary publication.
use crate::branch::{
    ProductBranchObservation, ProductBranchReferenceCell, WorldProductMovementPermit,
};
use crate::durability::{
    FollowerFlightClaim, WorldDurableArtifact, WorldDurableMediumBinding, WorldDurableMediumDenial,
    WorldOccurrenceCustody, WorldOccurrenceFollower, WorldOccurrenceFollowerFate,
    WorldRelationalCommitEvidence, WorldRelationalEvidence,
};
use crate::publication::ActiveAttemptCustody;
use std::sync::{Arc, Mutex};

#[derive(Debug)]
pub(super) struct BundledOccurrenceFollower {
    binding: Arc<WorldDurableMediumBinding>,
    cell: ProductBranchReferenceCell,
    expected: ProductBranchObservation,
    state: Mutex<FollowerState>,
}

#[derive(Debug, Default)]
struct FollowerState {
    occurrence: Option<WorldOccurrenceCustody>,
    permit: Option<WorldProductMovementPermit>,
    evidence: Option<WorldRelationalEvidence>,
    fate: Option<WorldOccurrenceFollowerFate>,
    /// The occurrences journal flight, from framing until the member's fate.
    flight: Option<FollowerFlightClaim>,
}

/// Detaches the thread-bound follower if the Relational leg unwinds before
/// [`Self::reclaim`] runs.
pub(super) struct BundledOccurrenceFollowerGuard {
    follower: Option<Arc<BundledOccurrenceFollower>>,
}

impl BundledOccurrenceFollowerGuard {
    pub(super) fn reclaim(mut self, custody: &mut ActiveAttemptCustody) {
        if let Some(follower) = self.follower.take() {
            follower.reclaim(custody);
        }
    }
}

impl Drop for BundledOccurrenceFollowerGuard {
    fn drop(&mut self) {
        if let Some(follower) = self.follower.take() {
            follower.binding.detach_occurrence_follower();
        }
    }
}

impl BundledOccurrenceFollower {
    /// Lends the attempt's occurrence and offers it to this thread's next
    /// canonical commit. `None` leaves the attempt untouched.
    pub(super) fn attach(
        binding: Arc<WorldDurableMediumBinding>,
        cell: ProductBranchReferenceCell,
        expected: ProductBranchObservation,
        custody: &mut ActiveAttemptCustody,
    ) -> Option<BundledOccurrenceFollowerGuard> {
        let occurrence = custody.lend_occurrence()?;
        let follower = Arc::new(Self {
            binding,
            cell,
            expected,
            state: Mutex::new(FollowerState {
                occurrence: Some(occurrence),
                ..FollowerState::default()
            }),
        });
        if follower
            .binding
            .attach_occurrence_follower(follower.clone())
        {
            return Some(BundledOccurrenceFollowerGuard {
                follower: Some(follower),
            });
        }
        let occurrence = follower.state().occurrence.take();
        custody.return_occurrence(occurrence, None, None);
        None
    }

    /// Withdraws the offer and returns what the attempt lent, with the
    /// movement and evidence a committed member established.
    pub(super) fn reclaim(&self, custody: &mut ActiveAttemptCustody) {
        self.binding.detach_occurrence_follower();
        let mut state = self.state();
        let occurrence = state.occurrence.take();
        let (permit, bundled) = match state.fate {
            Some(WorldOccurrenceFollowerFate::Committed) => {
                (state.permit.take(), state.evidence.take())
            }
            // An unknown member keeps its movement barrier for recovery.
            Some(WorldOccurrenceFollowerFate::Unresolved) => (state.permit.take(), None),
            _ => (None, None),
        };
        drop(state);
        custody.return_occurrence(occurrence, permit, bundled);
    }

    fn state(&self) -> std::sync::MutexGuard<'_, FollowerState> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }
}

impl WorldOccurrenceFollower for BundledOccurrenceFollower {
    fn occurrence(
        &self,
        commit: WorldRelationalCommitEvidence,
    ) -> Result<WorldDurableArtifact, WorldDurableMediumDenial> {
        let mut state = self.state();
        if state.permit.is_some() || state.fate.is_some() || state.flight.is_some() {
            return Err(WorldDurableMediumDenial::PublicationBusy);
        }
        let evidence = WorldRelationalEvidence {
            commit: commit.commit,
            position: commit.position,
            digest: commit.digest,
        };
        let stamp = self.binding.occurrence_stamp();
        let subject = state
            .occurrence
            .as_mut()
            .ok_or(WorldDurableMediumDenial::Unavailable)?
            .finalize(evidence.clone(), stamp)?
            .clone();
        // The occurrence passes the same publication gates an ordinary
        // submission would, and holds its journal until the member settles.
        let flight = self.binding.claim_follower_flight(&subject)?;
        // The head is judged here, before the commit that carries the
        // decision can be written.
        let permit = match self
            .cell
            .begin_durable_movement(&self.expected, subject.clone())
        {
            Ok(permit) => permit,
            Err(_) => {
                flight.settle(WorldOccurrenceFollowerFate::ProvenNoEffect);
                return Err(WorldDurableMediumDenial::PublicationBusy);
            }
        };
        state.permit = Some(permit);
        state.evidence = Some(evidence);
        state.flight = Some(flight);
        Ok(subject)
    }

    fn settle(&self, fate: WorldOccurrenceFollowerFate) {
        let mut state = self.state();
        state.fate = Some(fate);
        if let Some(flight) = state.flight.take() {
            flight.settle(fate);
        }
        if matches!(
            fate,
            WorldOccurrenceFollowerFate::ProvenNoEffect | WorldOccurrenceFollowerFate::Declined
        ) {
            if let Some(permit) = state.permit.take() {
                permit.proven_no_effect();
            }
        }
    }
}
