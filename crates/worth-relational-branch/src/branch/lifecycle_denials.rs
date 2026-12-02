use crate::branch::transition::durable_step::RelationalBranchTransitionDenial;
use crate::durability::medium::RelationalDurablePublicationRefusal;
use crate::history::data::BranchId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelationalBranchArchiveDenial {
    OwnerUnavailable,
    ForeignRuntime,
    UnknownBranch(BranchId),
    AlreadyArchived(BranchId),
    Deleting(BranchId),
    GenerationOverflow,
    /// The medium proved the archive had no durable effect; nothing changed.
    DurablePublicationRefused(RelationalDurablePublicationRefusal),
    /// No branch transition sequence remains.
    TransitionSequenceExhausted,
    /// The retained transition's concrete storage cannot be represented.
    TransitionStorageExhausted,
    /// Restored transition data differs from this source's original prefix.
    TransitionOriginalPrefixMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelationalBranchDeleteDenial {
    OwnerUnavailable,
    ForeignRuntime,
    UnknownBranch(BranchId),
    MainBranch,
    RetentionBackpressure,
    RetentionIdentityExhausted,
    RetiredIdentityCapacityExhausted,
    OwnerFailure,
    /// The medium proved the deletion had no durable effect; nothing changed.
    DurablePublicationRefused(RelationalDurablePublicationRefusal),
    /// No branch transition sequence remains.
    TransitionSequenceExhausted,
    /// The retained transition's concrete storage cannot be represented.
    TransitionStorageExhausted,
    /// Restored transition data differs from this source's original prefix.
    TransitionOriginalPrefixMismatch,
}

/// Why a branch head could not be moved to an already-retained commit.
/// Every variant is a pre-effect refusal: the branch is exactly as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelationalBranchNavigationDenial {
    OwnerUnavailable,
    ForeignRuntime,
    UnknownBranch(BranchId),
    /// Only a live branch moves; an archived or deleting one does not.
    InactiveBranch(BranchId),
    /// The expected basis no longer describes the branch's live head.
    StaleExpectedHead,
    /// The target belongs to another runtime, or its retained root does not
    /// describe the target head it names.
    TargetMismatch,
    /// The target is already the branch's head; navigation always moves.
    AlreadyAtTarget,
    GenerationOverflow,
    TruthVersionOverflow,
    RetentionCapacityExhausted,
    RetentionOwnerUnavailable,
    /// The target's inherited derived-index selection could not be prepared.
    DerivedIndexPreparation,
    /// The branch's persistent naming cannot be moved to the target: its
    /// basis is below the name index's retention floor, or no lead holds the
    /// naming of the commit a redo returns to.
    NamingUnavailable,
    /// The medium proved the navigation had no durable effect; nothing changed.
    DurablePublicationRefused(RelationalDurablePublicationRefusal),
    /// No branch transition sequence remains.
    TransitionSequenceExhausted,
    /// The retained transition's concrete storage cannot be represented.
    TransitionStorageExhausted,
    /// Restored transition data differs from this source's original prefix.
    TransitionOriginalPrefixMismatch,
}

impl RelationalBranchTransitionDenial for RelationalBranchNavigationDenial {
    fn durable_publication_refused(refusal: RelationalDurablePublicationRefusal) -> Self {
        Self::DurablePublicationRefused(refusal)
    }

    fn transition_sequence_exhausted() -> Self {
        Self::TransitionSequenceExhausted
    }

    fn transition_storage_exhausted() -> Self {
        Self::TransitionStorageExhausted
    }

    fn transition_original_prefix_mismatch() -> Self {
        Self::TransitionOriginalPrefixMismatch
    }
}

impl RelationalBranchTransitionDenial for RelationalBranchArchiveDenial {
    fn durable_publication_refused(refusal: RelationalDurablePublicationRefusal) -> Self {
        Self::DurablePublicationRefused(refusal)
    }

    fn transition_sequence_exhausted() -> Self {
        Self::TransitionSequenceExhausted
    }

    fn transition_storage_exhausted() -> Self {
        Self::TransitionStorageExhausted
    }

    fn transition_original_prefix_mismatch() -> Self {
        Self::TransitionOriginalPrefixMismatch
    }
}

impl RelationalBranchTransitionDenial for RelationalBranchDeleteDenial {
    fn durable_publication_refused(refusal: RelationalDurablePublicationRefusal) -> Self {
        Self::DurablePublicationRefused(refusal)
    }

    fn transition_sequence_exhausted() -> Self {
        Self::TransitionSequenceExhausted
    }

    fn transition_storage_exhausted() -> Self {
        Self::TransitionStorageExhausted
    }

    fn transition_original_prefix_mismatch() -> Self {
        Self::TransitionOriginalPrefixMismatch
    }
}
