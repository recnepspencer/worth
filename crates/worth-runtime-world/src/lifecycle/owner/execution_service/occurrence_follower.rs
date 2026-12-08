//! A plain Relational attempt's occurrence, offered to its canonical commit.
//!
//! When the original open is staged, it shares the canonical commit and
//! occurrence's WAL member. Blob custody shares that member even when the
//! original open was already acknowledged. Before the Relational leg publishes,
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
    WorldOccurrenceFollowerScope, WorldRelationalCommitEvidence, WorldRelationalEvidence,
};
use crate::publication::ActiveAttemptCustody;
use std::sync::{Arc, Mutex};

#[derive(Debug)]
pub(super) struct BundledOccurrenceFollower {
    binding: Arc<WorldDurableMediumBinding>,
    cell: ProductBranchReferenceCell,
    expected: ProductBranchObservation,
    head_moves: crate::publication::HeadMoves,
    head_move: crate::head_move::WorldHeadMove,
    requires_blob_promotion: bool,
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
    /// The commit's admitted head move and the entry its member carries.
    admission: Option<crate::head_move::HeadMoveAdmission>,
    head_follower: Option<Arc<dyn crate::head_move::WorldHeadMoveFollower>>,
    blob_promotion: Option<crate::global_relational::blobs::BlobPromotion>,
}

pub(super) struct BundledOccurrenceFollowerGuard {
    scope: WorldOccurrenceFollowerScope,
    follower: Arc<BundledOccurrenceFollower>,
}

impl BundledOccurrenceFollowerGuard {
    pub(super) fn reclaim(self, custody: &mut ActiveAttemptCustody) {
        drop(self.scope);
        self.follower.reclaim(custody);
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
        let (head_moves, head_move) = custody.bundled_head_move(&expected);
        let occurrence = custody.lend_occurrence()?;
        let blob_promotion = custody.take_blob_promotion();
        let follower = Arc::new(Self {
            binding,
            cell,
            expected,
            head_moves,
            head_move,
            requires_blob_promotion: blob_promotion.is_some(),
            state: Mutex::new(FollowerState {
                occurrence: Some(occurrence),
                blob_promotion,
                ..FollowerState::default()
            }),
        });
        if let Some(scope) = follower.binding.scope_occurrence_follower(follower.clone()) {
            return Some(BundledOccurrenceFollowerGuard { scope, follower });
        }
        let mut state = follower.state();
        custody.return_occurrence(state.occurrence.take(), None, None);
        if let Some(promotion) = state.blob_promotion.take() {
            custody.bind_blob_promotion(promotion);
        }
        None
    }

    /// Withdraws the offer and returns what the attempt lent, with the
    /// movement and evidence a committed member established.
    pub(super) fn reclaim(&self, custody: &mut ActiveAttemptCustody) {
        let mut state = self.state();
        let occurrence = state.occurrence.take();
        let admission = state.admission.take();
        let (permit, bundled) = match state.fate {
            Some(WorldOccurrenceFollowerFate::Committed) => {
                if let Some(admission) = admission {
                    custody.return_commit_admission(admission);
                }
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
        // The cross-branch admission is judged under the same writer, before
        // the commit carrying it can be written.
        let mut head_move = self.head_move.clone();
        head_move.kind = crate::head_move::WorldHeadMoveKind::Commit {
            relational: Some(worth_relational::facade::history::CommitId(commit.commit)),
        };
        let mut admission =
            match crate::head_move::admit_head_move(self.head_moves.as_ref(), &head_move) {
                Ok(admission) => admission,
                Err(_) => {
                    flight.settle(WorldOccurrenceFollowerFate::ProvenNoEffect);
                    permit.proven_no_effect();
                    return Err(WorldDurableMediumDenial::PublicationBusy);
                }
            };
        if let Some(promotion) = state.blob_promotion.take() {
            admission.join_blob_promotion(head_move.head.expect("prepared head"), promotion);
        }
        state.head_follower = admission.take_follower();
        state.admission = Some(admission);
        state.permit = Some(permit);
        state.evidence = Some(evidence);
        state.flight = Some(flight);
        Ok(subject)
    }

    fn is_mandatory(&self) -> bool {
        self.head_moves.is_some() || self.requires_blob_promotion
    }

    fn head_move(&self) -> Option<Arc<dyn crate::head_move::WorldHeadMoveFollower>> {
        self.state().head_follower.clone()
    }

    fn settle(&self, fate: WorldOccurrenceFollowerFate) {
        let mut state = self.state();
        state.fate = Some(fate);
        if let Some(head) = state.head_follower.take() {
            head.settle(match fate {
                WorldOccurrenceFollowerFate::Committed => {
                    crate::head_move::WorldHeadMoveFate::Published
                }
                WorldOccurrenceFollowerFate::Unresolved => {
                    crate::head_move::WorldHeadMoveFate::Unresolved
                }
                WorldOccurrenceFollowerFate::ProvenNoEffect
                | WorldOccurrenceFollowerFate::Declined => {
                    crate::head_move::WorldHeadMoveFate::ProvenNoEffect
                }
            });
        }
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
