//! Typed failures at Query's authorization dependencies.
use super::{AuthorizationRefusal, WorthQueryOperationAuthorizationDenial as Denial};
use crate::domain_computation::primary_graph::application_contribution::request_execution::WorthQueryForeignAdvancementPhase;
use crate::domain_computation::provider_session::WorthQueryManagedGraphWorkSessionStartDenial;
use std::{error::Error, fmt, sync::Arc};
use worth_execution::ChargedBytes;
use worth_query_admission::facade::graph_obligation::{
    WorthQueryGraphObligationSelectionDenial, WorthQueryGraphWorkAdmissionDenial,
};
use worth_query_declaration::facade::application_schema::{
    ApplicationValueEncodeDenial, ApplicationValueValidationDenial,
};
use worth_query_execution_contracts::facade::runtime_time::WorthQueryRuntimeTimeDenial;
use worth_query_installation::facade::WorthQueryApplicationOperationInstallationDenial;
use worth_relational::facade::authorization::{
    RelationalAuthorizationObservationDenial, RelationalAuthorizationPlanDenial,
};
use worth_relational::facade::indexes::DerivedIndexMaintenanceDenial;
use worth_runtime_bridge::facade::BridgeAuthorizationDenial;

#[derive(Eq, PartialEq)]
pub(super) enum NativeAuthorizationCause {
    Clock(WorthQueryRuntimeTimeDenial),
    Bridge(BridgeAuthorizationDenial),
    Observation(RelationalAuthorizationObservationDenial),
    Plan(RelationalAuthorizationPlanDenial),
    GraphSelection(WorthQueryGraphObligationSelectionDenial),
    GraphAdmission(WorthQueryGraphWorkAdmissionDenial),
    GraphSession(WorthQueryManagedGraphWorkSessionStartDenial),
    SelectorIndex(DerivedIndexMaintenanceDenial),
    OperationInstallation(WorthQueryApplicationOperationInstallationDenial),
    InputEncoding(ApplicationValueEncodeDenial),
    InputValidation(ApplicationValueValidationDenial),
    ProductSelection(
        worth_query_execution_contracts::facade::WorthQueryProductBranchAdmissionDenial,
    ),
    ForeignPhase(WorthQueryForeignAdvancementPhase),
    EntityResolution(worth_query_execution_contracts::facade::WorthQueryEntityResolutionDenial),
    DurableDependencies(
        worth_relational::facade::authorization::RelationalAuthorizationDependencyDenial,
    ),
    GrantLookup(worth_relational::facade::indexes::BoundedRelationJoinLookupDenial),
}

impl fmt::Debug for NativeAuthorizationCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Clock(cause) => f.debug_tuple("Clock").field(cause).finish(),
            Self::Bridge(cause) => f.debug_tuple("Bridge").field(&cause.kind()).finish(),
            Self::Observation(cause) => f
                .debug_tuple("Observation")
                .field(&format_args!("{cause}"))
                .finish(),
            Self::Plan(cause) => f.debug_tuple("Plan").field(cause).finish(),
            Self::GraphSelection(cause) => f
                .debug_tuple("GraphSelection")
                .field(&cause.kind())
                .finish(),
            Self::GraphAdmission(_) => f.write_str("GraphAdmission"),
            Self::GraphSession(cause) => f.debug_tuple("GraphSession").field(cause).finish(),
            Self::SelectorIndex(_) => f.write_str("SelectorIndex"),
            Self::OperationInstallation(cause) => f
                .debug_tuple("OperationInstallation")
                .field(&cause.kind())
                .finish(),
            Self::InputEncoding(_) => f.write_str("InputEncoding"),
            Self::InputValidation(_) => f.write_str("InputValidation"),
            Self::ProductSelection(_) => f.write_str("ProductSelection"),
            Self::ForeignPhase(_) => f.write_str("ForeignPhase"),
            Self::EntityResolution(_) => f.write_str("EntityResolution"),
            Self::DurableDependencies(_) => f.write_str("DurableDependencies"),
            Self::GrantLookup(cause) => f.debug_tuple("GrantLookup").field(&cause.kind()).finish(),
        }
    }
}

impl NativeAuthorizationCause {
    pub(super) fn error(&self) -> &(dyn Error + 'static) {
        match self {
            Self::Clock(cause) => cause,
            Self::Bridge(cause) => cause,
            Self::Observation(cause) => cause,
            Self::Plan(cause) => cause,
            Self::GraphSelection(cause) => cause,
            Self::GraphAdmission(cause) => cause,
            Self::GraphSession(cause) => cause,
            Self::SelectorIndex(cause) => cause,
            Self::OperationInstallation(cause) => cause,
            Self::InputEncoding(cause) => cause,
            Self::InputValidation(cause) => cause,
            Self::ProductSelection(cause) => cause,
            Self::ForeignPhase(cause) => cause,
            Self::EntityResolution(cause) => cause,
            Self::DurableDependencies(cause) => cause,
            Self::GrantLookup(cause) => cause,
        }
    }
}

impl ChargedBytes for NativeAuthorizationCause {
    fn additional_charged_bytes(&self) -> u64 {
        let detail = match self {
            Self::Bridge(cause) => cause.subject().len() as u64,
            Self::GraphSelection(cause) => cause.additional_charged_bytes(),
            Self::GraphAdmission(cause) => cause.additional_charged_bytes(),
            _ => 0,
        };
        (worth_foundational::allocation_layout::arc_bytes::<Self>().expect("sized Arc layout")
            as u64)
            .saturating_add(detail)
    }
}

impl Denial {
    pub fn trusted_time_unavailable(subject: &str, cause: WorthQueryRuntimeTimeDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::TrustedTimeUnavailable,
            subject,
            NativeAuthorizationCause::Clock(cause),
        )
    }

    pub fn bridge_evaluation_rejected(subject: &str, cause: BridgeAuthorizationDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::BridgeEvaluationRejected,
            subject,
            NativeAuthorizationCause::Bridge(cause),
        )
    }

    pub fn relational_observation_rejected(
        subject: &str,
        cause: RelationalAuthorizationObservationDenial,
    ) -> Self {
        if let RelationalAuthorizationObservationDenial::Execution(execution) = &cause {
            let mut denial = super::relational_read_denial(*execution, subject);
            denial.native_cause = Some(Arc::new(NativeAuthorizationCause::Observation(cause)));
            return denial;
        }
        Self::retaining(
            AuthorizationRefusal::RelationalObservationRejected,
            subject,
            NativeAuthorizationCause::Observation(cause),
        )
    }

    pub fn invalid_authorization_plan(
        subject: &str,
        cause: RelationalAuthorizationPlanDenial,
    ) -> Self {
        Self::retaining(
            AuthorizationRefusal::InvalidInstalledPolicy,
            subject,
            NativeAuthorizationCause::Plan(cause),
        )
    }

    pub fn selector_index_denied(subject: &str, cause: DerivedIndexMaintenanceDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::GraphWorkAdmissionUnavailable,
            subject,
            NativeAuthorizationCause::SelectorIndex(cause),
        )
    }

    pub fn graph_session_denied(
        subject: &str,
        cause: WorthQueryManagedGraphWorkSessionStartDenial,
    ) -> Self {
        Self::retaining(
            AuthorizationRefusal::GraphWorkAdmissionUnavailable,
            subject,
            NativeAuthorizationCause::GraphSession(cause),
        )
    }

    pub fn graph_admission_denied(
        subject: &str,
        cause: WorthQueryGraphWorkAdmissionDenial,
    ) -> Self {
        Self::retaining(
            AuthorizationRefusal::GraphWorkAdmissionUnavailable,
            subject,
            NativeAuthorizationCause::GraphAdmission(cause),
        )
    }

    pub fn graph_selection_denied(
        subject: &str,
        cause: WorthQueryGraphObligationSelectionDenial,
    ) -> Self {
        Self::retaining(
            AuthorizationRefusal::GraphWorkAdmissionUnavailable,
            subject,
            NativeAuthorizationCause::GraphSelection(cause),
        )
    }

    pub fn installed_operation_rejected(
        subject: &str,
        cause: WorthQueryApplicationOperationInstallationDenial,
    ) -> Self {
        Self::retaining(
            AuthorizationRefusal::StaleInstalledOperation,
            subject,
            NativeAuthorizationCause::OperationInstallation(cause),
        )
    }

    pub fn input_encoding_rejected(subject: &str, cause: ApplicationValueEncodeDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::InvalidOperationInput,
            subject,
            NativeAuthorizationCause::InputEncoding(cause),
        )
    }

    pub fn input_validation_rejected(
        subject: &str,
        cause: ApplicationValueValidationDenial,
    ) -> Self {
        Self::retaining(
            AuthorizationRefusal::InvalidOperationInput,
            subject,
            NativeAuthorizationCause::InputValidation(cause),
        )
    }

    pub fn product_selection_rejected(
        subject: &str,
        cause: worth_query_execution_contracts::facade::WorthQueryProductBranchAdmissionDenial,
    ) -> Self {
        Self::retaining(
            AuthorizationRefusal::GraphWorkAdmissionUnavailable,
            subject,
            NativeAuthorizationCause::ProductSelection(cause),
        )
    }

    pub fn foreign_phase(subject: &str, cause: WorthQueryForeignAdvancementPhase) -> Self {
        Self::retaining(
            AuthorizationRefusal::ForeignPhase,
            subject,
            NativeAuthorizationCause::ForeignPhase(cause),
        )
    }

    pub fn principal_encoding_rejected(subject: &str, cause: ApplicationValueEncodeDenial) -> Self {
        Self::retaining(
            AuthorizationRefusal::StalePrincipal,
            subject,
            NativeAuthorizationCause::InputEncoding(cause),
        )
    }

    pub fn capability_resolution_rejected(
        subject: &str,
        cause: worth_query_execution_contracts::facade::WorthQueryEntityResolutionDenial,
    ) -> Self {
        if let worth_query_execution_contracts::facade::WorthQueryEntityResolutionDenialKind::Stopped(stop) = cause.kind() {
            let mut denial = super::relational_read_denial(stop, subject);
            denial.native_cause = Some(Arc::new(NativeAuthorizationCause::EntityResolution(cause)));
            return denial;
        }
        Self::retaining(
            AuthorizationRefusal::CapabilityProjectionRejected,
            subject,
            NativeAuthorizationCause::EntityResolution(cause),
        )
    }

    pub fn grant_lookup_rejected(
        subject: &str,
        cause: worth_relational::facade::indexes::BoundedRelationJoinLookupDenial,
    ) -> Self {
        Self::retaining(
            AuthorizationRefusal::InvalidInstalledPolicy,
            subject,
            NativeAuthorizationCause::GrantLookup(cause),
        )
    }

    pub fn durable_dependencies_rejected(
        subject: &str,
        cause: worth_relational::facade::authorization::RelationalAuthorizationDependencyDenial,
    ) -> Self {
        Self::retaining(
            AuthorizationRefusal::InconsistentDecision,
            subject,
            NativeAuthorizationCause::DurableDependencies(cause),
        )
    }

    fn retaining(
        refusal: AuthorizationRefusal,
        subject: &str,
        cause: NativeAuthorizationCause,
    ) -> Self {
        let mut denial = Self::new(
            super::WorthQueryOperationAuthorizationDenialKind::Refused(refusal),
            subject,
        );
        denial.native_cause = Some(Arc::new(cause));
        denial
    }
}
