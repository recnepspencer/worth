//! The World occurrence that commits in the same WAL member as the Relational
//! canonical commit it settles.
//!
//! World attaches one follower before its Relational leg publishes. The Home
//! adapter asks it for the occurrence once the canonical commit is framed and
//! still unwritten: the follower finalizes the occurrence over that commit's
//! exact evidence and admits the product movement against the expected head,
//! both before any effect. A refusal there means the commit is not written
//! either. The follower then learns what became of the shared member; only a
//! committed member lets World observe its occurrence receipt.
use super::WorldDurableMediumDenial;
use crate::durability::WorldDurableArtifact;

/// A framed canonical commit's identity, position and artifact digest.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorldRelationalCommitEvidence {
    pub commit: u64,
    pub position: u64,
    pub digest: [u8; 32],
}

/// What became of the WAL member the occurrence was offered to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorldOccurrenceFollowerFate {
    /// The occurrence is durable with its commit; World observes its receipt
    /// through the ordinary publication of the same subject.
    Committed,
    /// The commit was written without the occurrence; World publishes the
    /// occurrence through its ordinary path.
    Declined,
    /// Neither the commit nor the occurrence was written.
    ProvenNoEffect,
    /// The member's fate is unknown until recovery.
    Unresolved,
}

/// Implemented by World; called by the trusted Home adapter under the Home
/// journal writer, so it performs no journal publication itself.
pub trait WorldOccurrenceFollower: std::fmt::Debug + Send + Sync {
    fn occurrence(
        &self,
        evidence: WorldRelationalCommitEvidence,
    ) -> Result<WorldDurableArtifact, WorldDurableMediumDenial>;
    fn settle(&self, fate: WorldOccurrenceFollowerFate);
    /// Whether the commit must refuse unless the complete bundle publishes.
    fn is_mandatory(&self) -> bool {
        false
    }
    /// The admitted head move's entry, after `occurrence` succeeded. Its
    /// fate is the shared member's fate.
    fn head_move(&self) -> Option<std::sync::Arc<dyn crate::head_move::WorldHeadMoveFollower>> {
        None
    }
}
