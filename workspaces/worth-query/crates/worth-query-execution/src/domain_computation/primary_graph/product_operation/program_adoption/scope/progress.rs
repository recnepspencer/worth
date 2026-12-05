use worth_runtime_world::facade::NoEffectCompositePublication;

use super::super::{WorthQueryPerformedBranchAdoption, WorthQueryUnpublishedBranchAdoption};
use crate::basis::WorthQueryProductBranch;

/// The disposition of one branch already attempted in a branch-set adoption.
pub enum WorthQueryBranchSetAdoptionProgress {
    /// Historical DATA after reopen; no live publication receipt is reconstructed.
    RecordedPerformed {
        branch: WorthQueryProductBranch,
        commit: worth_foundational::facade::DurableCompositeCommitIdentity,
        source: worth_foundational_identities::facade::CanonicalDigestId,
        target: worth_foundational_identities::facade::CanonicalDigestId,
    },
    /// The recorded stop had no owner effect; diagnostic text grants no authority.
    RecordedNoEffect {
        branch: WorthQueryProductBranch,
        diagnostic: String,
    },
    /// The host call was refused before any owner effects.
    ExecutionDenied {
        branch: WorthQueryProductBranch,
        cause: worth_query_execution_contracts::facade::WorthQueryAdvancementDenial,
    },
    /// The branch's adoption is published.
    Performed {
        branch: WorthQueryProductBranch,
        adoption: WorthQueryPerformedBranchAdoption,
    },
    /// The branch's publication had no effect: nothing was published.
    NoEffect {
        branch: WorthQueryProductBranch,
        no_effect: NoEffectCompositePublication,
    },
    /// Some owners moved, but the branch's product head did not. Recover
    /// publication.
    ProductUnpublished {
        branch: WorthQueryProductBranch,
        adoption: WorthQueryUnpublishedBranchAdoption,
    },
}

impl WorthQueryBranchSetAdoptionProgress {
    pub const fn branch(&self) -> WorthQueryProductBranch {
        match self {
            Self::RecordedPerformed { branch, .. }
            | Self::RecordedNoEffect { branch, .. }
            | Self::ExecutionDenied { branch, .. }
            | Self::Performed { branch, .. }
            | Self::NoEffect { branch, .. }
            | Self::ProductUnpublished { branch, .. } => *branch,
        }
    }

    pub const fn performed(&self) -> Option<&WorthQueryPerformedBranchAdoption> {
        match self {
            Self::Performed { adoption, .. } => Some(adoption),
            Self::RecordedPerformed { .. }
            | Self::RecordedNoEffect { .. }
            | Self::ExecutionDenied { .. }
            | Self::NoEffect { .. }
            | Self::ProductUnpublished { .. } => None,
        }
    }

    pub const fn no_effect(&self) -> Option<&NoEffectCompositePublication> {
        match self {
            Self::NoEffect { no_effect, .. } => Some(no_effect),
            Self::RecordedPerformed { .. }
            | Self::RecordedNoEffect { .. }
            | Self::ExecutionDenied { .. }
            | Self::Performed { .. }
            | Self::ProductUnpublished { .. } => None,
        }
    }

    pub const fn unpublished(&self) -> Option<&WorthQueryUnpublishedBranchAdoption> {
        match self {
            Self::ProductUnpublished { adoption, .. } => Some(adoption),
            Self::RecordedPerformed { .. }
            | Self::RecordedNoEffect { .. }
            | Self::ExecutionDenied { .. }
            | Self::Performed { .. }
            | Self::NoEffect { .. } => None,
        }
    }
}
