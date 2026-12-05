use crate::branch::{ProductBranchObservation, ProductBranchReferenceSnapshot};
use std::sync::Arc;
use worth_relational::facade::durability::{
    RelationalDurableMediumFailure, RelationalDurablePublicationRefusal,
};
use worth_relational::facade::mvcc::RelationalPublicationDenial;
use worth_runtime_world_history_dag::facade::MergeParentsDenial;

/// Typed causes for a no-effect terminal. All of these mean no owner and no
/// product reference moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoEffectCause {
    DurableOpenRequired,
    ExecutionRequest(worth_execution::WorkCeilingDenial),
    StaleExpectedProductHead,
    CancelledBeforeEffect,
    DeadlineBeforeEffect,
    OwnerDeniedBeforeEffect,
    RelationalDenied(Arc<RelationalPublicationDenial>),
    CurrentReadDependency(super::CurrentProductReadDependencyDenial),
    StaleIncarnation,
    CorrespondenceRebindRequired,
    /// Bridge refused the predecessor's exact correspondence before any effect.
    CorrespondenceAdmissionDenied(
        worth_runtime_bridge::facade::RuntimeWorldCorrespondenceAdmissionDenial,
    ),
    ReferenceGenerationExhausted,
    CapacityExhausted,
    OwnerUnavailable,
    RelationalDeferred(worth_relational::facade::mvcc::RelationalPublicationDeferred),
    PreEffectFailure,
    /// The branch's protection refused before any owner effect.
    BranchProtection(crate::branch::BranchProtectionDenial),
    MergeParents(MergeParentsDenial),
}

impl NoEffectCause {
    /// The durable medium's own failure, when the medium is what refused and
    /// proved it took nothing.
    pub fn durable_medium_failure(&self) -> Option<&RelationalDurableMediumFailure> {
        match self {
            Self::RelationalDenied(denial) => match denial.as_ref() {
                RelationalPublicationDenial::DurablePublicationRefused(
                    RelationalDurablePublicationRefusal::ProvenNoEffect(failure),
                ) => Some(failure),
                _ => None,
            },
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NoEffectCompositePublication {
    cause: NoEffectCause,
    expected_head: Option<ProductBranchObservation>,
    observed_head: Option<ProductBranchReferenceSnapshot>,
}

impl NoEffectCompositePublication {
    pub(crate) fn new(
        cause: NoEffectCause,
        expected_head: Option<ProductBranchObservation>,
    ) -> Self {
        Self {
            cause,
            expected_head,
            observed_head: None,
        }
    }

    pub(crate) fn with_observed_head(
        mut self,
        observed_head: Option<ProductBranchReferenceSnapshot>,
    ) -> Self {
        self.observed_head = observed_head;
        self
    }

    pub fn cause(&self) -> NoEffectCause {
        self.cause.clone()
    }

    pub fn expected_head(&self) -> Option<&ProductBranchObservation> {
        self.expected_head.as_ref()
    }

    pub fn observed_head(&self) -> Option<&ProductBranchReferenceSnapshot> {
        self.observed_head.as_ref()
    }
}

use worth_execution::report::Disposition::{CorrectInput, Escalate, Final, Reauthorize, Retry};
use worth_execution::report::RetryHint::{AfterBackoff, AfterBasisAdvance, WithFreshAuthority};

crate::denial_report::world_denial_report!(NoEffectCause, "no_effect", {
    Self::DurableOpenRequired => (
        "durable_open_required",
        "The publication must have a durable World open.",
        (InvalidInput, CorrectInput)
    ),
    Self::ExecutionRequest(cause) => (
        "execution_request",
        "The execution request refused the World publication before effect.",
        (from cause)
    ),
    Self::StaleExpectedProductHead => (
        "stale_expected_product_head",
        "The expected World product head has moved.",
        (Conflict, Retry(AfterBasisAdvance))
    ),
    Self::CancelledBeforeEffect => (
        "cancelled_before_effect",
        "The World publication was cancelled before effect.",
        (Cancelled, Final)
    ),
    Self::DeadlineBeforeEffect => (
        "deadline_before_effect",
        "The World publication deadline elapsed before effect.",
        (DeadlineElapsed, Final)
    ),
    Self::OwnerDeniedBeforeEffect => (
        "owner_denied_before_effect",
        "A component owner refused the World publication before effect.",
        (Conflict, Final)
    ),
    Self::RelationalDenied(cause) => (
        "relational_denied",
        "Relational denied the World publication before effect.",
        (with crate::denial_report::publication_admission(cause)); cause.as_ref()
    ),
    Self::CurrentReadDependency(cause) => (
        "current_read_dependency",
        "The current read dependency refused the World publication.",
        (from cause)
    ),
    Self::StaleIncarnation => (
        "stale_incarnation",
        "The World publication targets a stale branch incarnation.",
        (Conflict, Retry(WithFreshAuthority))
    ),
    Self::CorrespondenceRebindRequired => (
        "correspondence_rebind_required",
        "Rebind the component correspondence before attempting World publication.",
        (Authorization, Reauthorize)
    ),
    Self::CorrespondenceAdmissionDenied(cause) => (
        "correspondence_admission_denied",
        "Bridge refused the World publication correspondence.",
        (with crate::denial_report::correspondence_posture(cause)); cause
    ),
    Self::ReferenceGenerationExhausted => (
        "reference_generation_exhausted",
        "The World reference generation sequence is exhausted.",
        (Exhausted, Final)
    ),
    Self::CapacityExhausted => (
        "capacity_exhausted",
        "No World publication capacity is available.",
        (Exhausted, Retry(AfterBackoff))
    ),
    Self::OwnerUnavailable => (
        "owner_unavailable",
        "The World publication owner is unavailable.",
        (Unavailable, Retry(WithFreshAuthority))
    ),
    Self::RelationalDeferred(cause) => (
        "relational_deferred",
        "Relational deferred the World publication before effect.",
        (with crate::denial_report::publication_deferred(cause)); cause
    ),
    Self::BranchProtection(cause) => (
        "branch_protection",
        "The branch's protection refused the publication before effect.",
        (from cause)
    ),
    Self::MergeParents(cause) => (
        "merge_parents",
        "The publication's merge parents were refused before effect.",
        (with crate::denial_report::merge_parents_posture(cause)); cause
    ),
    Self::PreEffectFailure => (
        "pre_effect_failure",
        "The World publication failed before effect.",
        (Defect, Escalate)
    ),
});

crate::denial_report::world_denial_report!(NoEffectCompositePublication, "publication", {
    Self { cause, .. } => ("no_effect", "The World publication ended before any effect.", (from cause)),
});
