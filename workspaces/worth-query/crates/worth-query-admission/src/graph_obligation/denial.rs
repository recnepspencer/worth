use crate::domain_computation::execution_resource_admission::WorthQueryExecutionResourceAdmissionDenial;
use crate::graph_read_access::WorthQueryGraphReadPlanReviewDenialKind;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryGraphObligationSelectionDenialKind {
    SubjectKindMismatch,
    MutationAuthorityRequired,
    ReadOnlyIntentCannotSelectMutation,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryGraphObligationSelectionDenial {
    kind: WorthQueryGraphObligationSelectionDenialKind,
    subject: String,
}

impl WorthQueryGraphObligationSelectionDenial {
    pub(super) fn new(
        kind: WorthQueryGraphObligationSelectionDenialKind,
        subject: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            subject: subject.into(),
        }
    }

    pub const fn kind(&self) -> WorthQueryGraphObligationSelectionDenialKind {
        self.kind
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum WorthQueryGraphWorkAdmissionDenial {
    Selection(WorthQueryGraphObligationSelectionDenial),
    IntentMismatch,
    UnsupportedOwner,
    GraphReadRequirementMismatch,
    GraphReadPlan(WorthQueryGraphReadPlanReviewDenialKind),
    ExecutionResource(WorthQueryExecutionResourceAdmissionDenial),
    ProviderSupportUnavailable,
    OperationAuthorityMismatch,
    ResourceAuthorityMismatch,
    InspectionAuthorityMismatch,
    ManagedIndexAuthorityMismatch,
    CapacityUnavailable,
    PlanIdentityExhausted,
    CapacityReservationIdentityExhausted,
}

impl worth_execution::ChargedBytes for WorthQueryGraphObligationSelectionDenial {
    fn additional_charged_bytes(&self) -> u64 {
        u64::try_from(self.subject.capacity()).unwrap_or(u64::MAX)
    }
}

impl worth_execution::ChargedBytes for WorthQueryGraphWorkAdmissionDenial {
    fn additional_charged_bytes(&self) -> u64 {
        match self {
            Self::Selection(cause) => {
                worth_execution::ChargedBytes::additional_charged_bytes(cause)
            }
            Self::ExecutionResource(cause) => {
                worth_execution::ChargedBytes::additional_charged_bytes(cause)
            }
            Self::IntentMismatch
            | Self::UnsupportedOwner
            | Self::GraphReadRequirementMismatch
            | Self::GraphReadPlan(_)
            | Self::ProviderSupportUnavailable
            | Self::OperationAuthorityMismatch
            | Self::ResourceAuthorityMismatch
            | Self::InspectionAuthorityMismatch
            | Self::ManagedIndexAuthorityMismatch
            | Self::CapacityUnavailable
            | Self::PlanIdentityExhausted
            | Self::CapacityReservationIdentityExhausted => 0,
        }
    }
}

use crate::domain_computation::execution_resource_admission::WorthQueryGraphCapacityReservationIdentityExhausted as ReservationIdentityExhausted;
impl From<ReservationIdentityExhausted> for WorthQueryGraphWorkAdmissionDenial {
    fn from(ReservationIdentityExhausted: ReservationIdentityExhausted) -> Self {
        Self::CapacityReservationIdentityExhausted
    }
}

crate::query_denial_report!(WorthQueryGraphObligationSelectionDenial, _denial => crate::query_denial_description!("query.admission.graph_obligation_selection", InvalidInput, "Graph obligation selection denied."));

impl std::error::Error for WorthQueryGraphObligationSelectionDenial {}

crate::query_denial_report!(WorthQueryGraphWorkAdmissionDenial, denial => {
    use crate::query_denial_description as description;
    match denial {
        Self::Selection(cause) => description!(
            "query.admission.graph_work_admission.selection",
            from cause,
            "Graph work admission: selection.",
        ),
        Self::IntentMismatch => description!(
            "query.admission.graph_work_admission.intent_mismatch",
            Conflict,
            "Graph work admission: intent mismatch.",
        ),
        Self::UnsupportedOwner => description!(
            "query.admission.graph_work_admission.unsupported_owner",
            InvalidInput,
            "Graph work admission: unsupported owner.",
        ),
        Self::GraphReadRequirementMismatch => description!(
            "query.admission.graph_work_admission.graph_read_requirement_mismatch",
            Conflict,
            "Graph work admission: graph read requirement mismatch.",
        ),
        Self::GraphReadPlan(cause) => description!(
            "query.admission.graph_work_admission.graph_read_plan",
            from cause,
            "Graph work admission: graph read plan.",
        ),
        Self::ExecutionResource(cause) => description!(
            "query.admission.graph_work_admission.execution_resource",
            from cause,
            "Graph work admission: execution resource.",
        ),
        Self::ProviderSupportUnavailable => description!(
            "query.admission.graph_work_admission.provider_support_unavailable",
            Unavailable,
            "Graph work admission: provider support unavailable.",
        ),
        Self::OperationAuthorityMismatch => description!(
            "query.admission.graph_work_admission.operation_authority_mismatch",
            Conflict,
            "Graph work admission: operation authority mismatch.",
        ),
        Self::ResourceAuthorityMismatch => description!(
            "query.admission.graph_work_admission.resource_authority_mismatch",
            Conflict,
            "Graph work admission: resource authority mismatch.",
        ),
        Self::InspectionAuthorityMismatch => description!(
            "query.admission.graph_work_admission.inspection_authority_mismatch",
            Conflict,
            "Graph work admission: inspection authority mismatch.",
        ),
        Self::ManagedIndexAuthorityMismatch => description!(
            "query.admission.graph_work_admission.managed_index_authority_mismatch",
            Conflict,
            "Graph work admission: managed index authority mismatch.",
        ),
        Self::CapacityUnavailable => description!(
            "query.admission.graph_work_admission.capacity_unavailable",
            Exhausted,
            "Graph work admission: capacity unavailable.",
        ),
        Self::PlanIdentityExhausted => description!(
            "query.admission.graph_work_admission.plan_identity_exhausted",
            Exhausted,
            "Graph work admission: plan identity exhausted.",
        ),
        Self::CapacityReservationIdentityExhausted => description!(
            "query.admission.graph_work_admission.capacity_reservation_identity_exhausted",
            Exhausted,
            "Graph work admission: capacity reservation identity exhausted.",
        ),
    }
});

impl std::error::Error for WorthQueryGraphWorkAdmissionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Selection(cause) => Some(cause),
            Self::ExecutionResource(cause) => Some(cause),
            Self::GraphReadPlan(cause) => Some(cause),
            Self::IntentMismatch
            | Self::UnsupportedOwner
            | Self::GraphReadRequirementMismatch
            | Self::ProviderSupportUnavailable
            | Self::OperationAuthorityMismatch
            | Self::ResourceAuthorityMismatch
            | Self::InspectionAuthorityMismatch
            | Self::ManagedIndexAuthorityMismatch
            | Self::CapacityUnavailable
            | Self::PlanIdentityExhausted
            | Self::CapacityReservationIdentityExhausted => None,
        }
    }
}
