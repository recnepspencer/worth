//! The installed authorization owner attests one exact move of one reference.
use std::sync::Arc;

/// What a move does to its reference.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ReferenceMoveKind {
    /// A commit authored directly on the reference.
    Write,
    /// A commit that merges another into the reference.
    Merge,
    /// The reference advances along first parents, without a commit.
    FastForward,
    /// A personal workspace reference moves to a commit it already retains,
    /// without a commit: one undo or redo step. Refused on any protected or
    /// shared reference.
    Navigate,
    /// The reference ends: it is deleted, replaced or archived.
    Retire,
    /// The reference's protection changes.
    Administer,
}

/// The exact reference state a move is decided against, as its owner reads it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReferenceMoveScope {
    /// The Home incarnation. A Memory Home has none and records 0.
    pub home_incarnation: u64,
    pub ref_incarnation: u64,
    pub expected_revision: u64,
    pub move_kind: ReferenceMoveKind,
    /// The reference whose data the principal's abilities are decided on.
    pub authority_ref: u64,
    /// That reference's revision: a grant or revocation there advances it.
    pub auth_epoch: u64,
    pub protection_epoch: u64,
}

/// Abilities the authorization owner found the principal to hold.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ReferenceMoveAbilities {
    pub merge: bool,
    /// The draft is the one a bound review packet was approved for.
    pub bound_review: bool,
    pub administer: bool,
    /// The bound review was approved by a principal that authored none of it:
    /// not its proposer, nor whoever resolved, sealed or submitted it.
    pub distinct_approver: bool,
}

/// One decided move. As recorded data it describes; only an
/// [`AdmittedReferenceMove`] authorizes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReferenceMoveDecision {
    pub scope: ReferenceMoveScope,
    pub draft_digest: [u8; 32],
    pub principal: [u8; 32],
    pub abilities: ReferenceMoveAbilities,
}

#[derive(Debug)]
pub struct InstalledReferenceMoveOwner {
    occurrence: Arc<()>,
}

/// The verifying half, installed in the World whose references move.
#[derive(Clone, Debug)]
pub struct InstalledReferenceMoveAuthority {
    occurrence: Arc<()>,
}

/// A decision this process's authorization owner made.
#[derive(Debug)]
pub struct AdmittedReferenceMove {
    occurrence: Arc<()>,
    decision: ReferenceMoveDecision,
}

impl InstalledReferenceMoveOwner {
    pub fn fresh() -> Self {
        Self {
            occurrence: Arc::new(()),
        }
    }

    pub fn authority(&self) -> InstalledReferenceMoveAuthority {
        InstalledReferenceMoveAuthority {
            occurrence: Arc::clone(&self.occurrence),
        }
    }

    pub fn admit_move(&self, decision: ReferenceMoveDecision) -> AdmittedReferenceMove {
        AdmittedReferenceMove {
            occurrence: Arc::clone(&self.occurrence),
            decision,
        }
    }
}

impl InstalledReferenceMoveAuthority {
    /// The decision, when this authority's own owner made it.
    pub fn admit(&self, admitted: &AdmittedReferenceMove) -> Option<ReferenceMoveDecision> {
        Arc::ptr_eq(&self.occurrence, &admitted.occurrence).then_some(admitted.decision)
    }
}
