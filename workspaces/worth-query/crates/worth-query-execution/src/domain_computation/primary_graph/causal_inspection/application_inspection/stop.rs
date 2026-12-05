//! Original owner causes and their backing survive the complete fresh request.
use super::{admission::InspectionAdmissionDenial, request::binding::InspectionBindingDenial};
use crate::domain_computation::primary_graph::admitted_capture::CaptureStop;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationQueryAdmissionDenial, WorthQueryEntityResolutionDenial,
};
use worth_execution::{ExecutionMemoryReservation, WorkCeilingDenial};
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenial;
mod captured_domain;
mod kind;
mod resource;
pub use resource::WorthQueryApplicationInspectionResourceRefusal;
mod canonical;
pub use canonical::WorthQueryApplicationInspectionCanonicalRefusal;
mod owner;
pub use owner::{
    DiagnosticComparisonDenial, FactlessCurrentness, OutputFieldCaptureFailure, OwnEffectOnReads,
    RebaseVerificationReason, WorthQueryApplicationDisclosureContractDenial,
    WorthQueryApplicationInspectionOwnerRefusal, WorthQueryApplicationInspectionStage,
    WorthQueryApplicationQueryGovernanceDenialKind, WorthQueryApplicationQueryInstallationDenial,
    WorthQueryApplicationQueryInstallationDenialKind, WorthQueryInspectionReadTerminalDenial,
    WorthQueryManagedGraphReadDenial, WorthQueryManagedGraphWorkSessionStartDenial,
};
#[cfg(test)]
mod output_tests;

pub enum InspectionCause {
    Unavailable,
    Advancement(WorthQueryAdvancementDenial),
    #[allow(
        dead_code,
        reason = "The typed diagnostic or custody payload stays owned through return and Drop; this owner does not inspect it"
    )]
    Selection(crate::basis::WorthQueryProductBranchAdmissionDenial),
    Binding(CaptureStop<InspectionBindingDenial>),
    #[allow(
        dead_code,
        reason = "The typed diagnostic or custody payload stays owned through return and Drop; this owner does not inspect it"
    )]
    Principal(WorthQueryPrincipalResolutionDenial),
    #[allow(
        dead_code,
        reason = "The typed diagnostic or custody payload stays owned through return and Drop; this owner does not inspect it"
    )]
    Scope(WorthQueryEntityResolutionDenial),
    #[allow(
        dead_code,
        reason = "The typed diagnostic or custody payload stays owned through return and Drop; this owner does not inspect it"
    )]
    Query(WorthQueryApplicationQueryAdmissionDenial),
    Admission(InspectionAdmissionDenial),
}

/// A coarse projection that exposes no protected original observation metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationInspectionStopKind {
    StaleIncarnation,
    Unavailable,
    Request,
    Admission,
}

/// Owns the exact failing cause and the same original request's ticket, last.
pub struct WorthQueryApplicationInspectionDenial {
    pub(super) cause: InspectionCause,
    _memory: Option<ExecutionMemoryReservation>,
}

impl WorthQueryApplicationInspectionDenial {
    /// A requested source/producer join refused after fresh diagnostic admission.
    pub fn producer_connection_refusal(&self) -> Option<super::WorthQueryProducerConnectionDenial> {
        self.connection_refusal()
            .and_then(super::connection::ConnectionRefusal::producer_denial)
    }

    /// Evaluation refusal after both original source and query diagnostics were admitted.
    pub fn producer_evaluation_refusal(&self) -> Option<super::WorthQueryProducerEvaluationDenial> {
        match self.producer_connection_refusal()? {
            super::WorthQueryProducerConnectionDenial::Evaluation(cause) => Some(cause),
            super::WorthQueryProducerConnectionDenial::ForeignSource
            | super::WorthQueryProducerConnectionDenial::SourceDisclosureUnavailable
            | super::WorthQueryProducerConnectionDenial::SourceDisclosureMismatch
            | super::WorthQueryProducerConnectionDenial::ProducerUnavailable
            | super::WorthQueryProducerConnectionDenial::PerformedInputsUnavailable
            | super::WorthQueryProducerConnectionDenial::SourceInputUnconnected
            | super::WorthQueryProducerConnectionDenial::OutputUnconnected => None,
        }
    }

    pub fn materialization_refusal(&self)->Option<crate::domain_computation::primary_graph::application_query::WorthQueryProjectionMaterializationRefusal>{
        match &self.cause {
            InspectionCause::Admission(cause) => match cause {
                InspectionAdmissionDenial::Rich(stop) => captured_domain::captured(stop).copied(),
                InspectionAdmissionDenial::Request(_)
                | InspectionAdmissionDenial::RequestControl(_)
                | InspectionAdmissionDenial::ForeignIssuedAccess
                | InspectionAdmissionDenial::MissingGraph
                | InspectionAdmissionDenial::MissingInspection
                | InspectionAdmissionDenial::Authorization(_)
                | InspectionAdmissionDenial::CurrentAuthorization(_)
                | InspectionAdmissionDenial::Capability(_)
                | InspectionAdmissionDenial::Scope(_)
                | InspectionAdmissionDenial::Security(_)
                | InspectionAdmissionDenial::Governance(_)
                | InspectionAdmissionDenial::FacetDenied
                | InspectionAdmissionDenial::DiagnosticAdmission(_)
                | InspectionAdmissionDenial::ComparisonParameters(_)
                | InspectionAdmissionDenial::Connection(_)
                | InspectionAdmissionDenial::MissingOriginalProjection
                | InspectionAdmissionDenial::RichSource(_)
                | InspectionAdmissionDenial::Comparison(_)
                | InspectionAdmissionDenial::DiagnosticContract(_)
                | InspectionAdmissionDenial::DiagnosticPreparation(_)
                | InspectionAdmissionDenial::Target(_)
                | InspectionAdmissionDenial::Storage(_)
                | InspectionAdmissionDenial::Plan(_)
                | InspectionAdmissionDenial::Session(_)
                | InspectionAdmissionDenial::Read(_)
                | InspectionAdmissionDenial::Terminal(_)
                | InspectionAdmissionDenial::Report(_) => None,
            },
            InspectionCause::Unavailable
            | InspectionCause::Advancement(_)
            | InspectionCause::Selection(_)
            | InspectionCause::Binding(_)
            | InspectionCause::Principal(_)
            | InspectionCause::Scope(_)
            | InspectionCause::Query(_) => None,
        }
    }

    /// Output join detail after fresh diagnostic admission; no identifiers or values.
    /// With multiple disclosed candidates, reports the longest satisfied prefix,
    /// retaining the first candidate in original order when equally deep.
    pub fn producer_output_refusal(
        &self,
    ) -> Option<super::WorthQueryProducerOutputConnectionDenial> {
        match self.connection_refusal()? {
            super::connection::ConnectionRefusal::Output(cause) => Some(*cause),
            super::connection::ConnectionRefusal::General(_)
            | super::connection::ConnectionRefusal::StorageReservation(_)
            | super::connection::ConnectionRefusal::StorageAllocation(_)
            | super::connection::ConnectionRefusal::Capture(_) => None,
        }
    }

    fn connection_refusal(&self) -> Option<&super::connection::ConnectionRefusal> {
        match &self.cause {
            InspectionCause::Admission(cause) => match cause {
                InspectionAdmissionDenial::Connection(stop) => captured_domain::captured(stop),
                InspectionAdmissionDenial::Request(_)
                | InspectionAdmissionDenial::RequestControl(_)
                | InspectionAdmissionDenial::ForeignIssuedAccess
                | InspectionAdmissionDenial::MissingGraph
                | InspectionAdmissionDenial::MissingInspection
                | InspectionAdmissionDenial::Authorization(_)
                | InspectionAdmissionDenial::CurrentAuthorization(_)
                | InspectionAdmissionDenial::Capability(_)
                | InspectionAdmissionDenial::Scope(_)
                | InspectionAdmissionDenial::Security(_)
                | InspectionAdmissionDenial::Governance(_)
                | InspectionAdmissionDenial::FacetDenied
                | InspectionAdmissionDenial::DiagnosticAdmission(_)
                | InspectionAdmissionDenial::ComparisonParameters(_)
                | InspectionAdmissionDenial::MissingOriginalProjection
                | InspectionAdmissionDenial::RichSource(_)
                | InspectionAdmissionDenial::Rich(_)
                | InspectionAdmissionDenial::Comparison(_)
                | InspectionAdmissionDenial::DiagnosticContract(_)
                | InspectionAdmissionDenial::DiagnosticPreparation(_)
                | InspectionAdmissionDenial::Target(_)
                | InspectionAdmissionDenial::Storage(_)
                | InspectionAdmissionDenial::Plan(_)
                | InspectionAdmissionDenial::Session(_)
                | InspectionAdmissionDenial::Read(_)
                | InspectionAdmissionDenial::Terminal(_)
                | InspectionAdmissionDenial::Report(_) => None,
            },
            InspectionCause::Unavailable
            | InspectionCause::Advancement(_)
            | InspectionCause::Selection(_)
            | InspectionCause::Binding(_)
            | InspectionCause::Principal(_)
            | InspectionCause::Scope(_)
            | InspectionCause::Query(_) => None,
        }
    }

    pub(super) fn new(cause: InspectionCause, memory: Option<ExecutionMemoryReservation>) -> Self {
        Self {
            cause,
            _memory: memory,
        }
    }

    pub fn kind(&self) -> WorthQueryApplicationInspectionStopKind {
        use WorthQueryApplicationInspectionStopKind as Kind;
        if self.resource_refusal().is_some() {
            return Kind::Request;
        }
        match &self.cause {
            InspectionCause::Admission(InspectionAdmissionDenial::Capability(denial))
                if denial.kind() == worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind::StaleIncarnation) => Kind::StaleIncarnation,
            InspectionCause::Admission(InspectionAdmissionDenial::CurrentAuthorization(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind::StaleIncarnation)))
            | InspectionCause::Admission(InspectionAdmissionDenial::Security(crate::basis::WorthQueryProductBranchAdmissionDenial::Refused(crate::basis::WorthQueryProductBranchAdmissionRefusalKind::StaleIncarnation))) => Kind::StaleIncarnation,
            InspectionCause::Admission(InspectionAdmissionDenial::Authorization(denial))
                if denial.kind() == crate::domain_computation::primary_graph::WorthQueryApplicationQueryAdmissionDenialKind::Authorization(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind::StaleIncarnation)) => Kind::StaleIncarnation,
            InspectionCause::Query(denial) if denial.kind() == crate::domain_computation::primary_graph::WorthQueryApplicationQueryAdmissionDenialKind::Authorization(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind::StaleIncarnation)) => Kind::StaleIncarnation,
            InspectionCause::Selection(crate::basis::WorthQueryProductBranchAdmissionDenial::Refused(crate::basis::WorthQueryProductBranchAdmissionRefusalKind::StaleIncarnation)) => Kind::StaleIncarnation,
            InspectionCause::Unavailable => Kind::Unavailable,
            InspectionCause::Advancement(_) | InspectionCause::Binding(CaptureStop::Request(_)) => {
                Kind::Request
            }
            InspectionCause::Admission(cause) => kind::admission(cause),
            InspectionCause::Binding(CaptureStop::Kernel(_))
            | InspectionCause::Selection(_)
            | InspectionCause::Principal(_)
            | InspectionCause::Scope(_)
            | InspectionCause::Query(_) => Kind::Admission,
        }
    }

    pub fn execution_stop(&self) -> Option<&WorkCeilingDenial> {
        match self.resource_refusal() {
            Some(WorthQueryApplicationInspectionResourceRefusal::Request(cause)) => Some(cause),
            None
            | Some(
                WorthQueryApplicationInspectionResourceRefusal::Advancement(_)
                | WorthQueryApplicationInspectionResourceRefusal::Kernel(_)
                | WorthQueryApplicationInspectionResourceRefusal::Native(_)
                | WorthQueryApplicationInspectionResourceRefusal::Lease(_)
                | WorthQueryApplicationInspectionResourceRefusal::Memory(_)
                | WorthQueryApplicationInspectionResourceRefusal::Allocation(_)
                | WorthQueryApplicationInspectionResourceRefusal::Array(_),
            ) => None,
        }
    }

    /// The actual original resource stop, including nested capture/report stages.
    pub fn resource_refusal(&self) -> Option<WorthQueryApplicationInspectionResourceRefusal<'_>> {
        resource::cause(&self.cause)
    }

    /// Canonical grammar/compiler refusal, distinct from the original resource stop.
    pub fn canonical_refusal(&self) -> Option<WorthQueryApplicationInspectionCanonicalRefusal<'_>> {
        canonical::cause(&self.cause)
    }

    /// The original owner's exact refusal, borrowed without replacing its cause.
    pub fn owner_refusal(&self) -> Option<WorthQueryApplicationInspectionOwnerRefusal<'_>> {
        owner::cause(&self.cause)
    }

    pub fn request_interruption(
        &self,
    ) -> Option<worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption>
    {
        match &self.cause {
            InspectionCause::Admission(cause) => match cause {
                InspectionAdmissionDenial::RequestControl(cause) => Some(*cause),
                InspectionAdmissionDenial::Request(_)
                | InspectionAdmissionDenial::ForeignIssuedAccess
                | InspectionAdmissionDenial::MissingGraph
                | InspectionAdmissionDenial::MissingInspection
                | InspectionAdmissionDenial::Authorization(_)
                | InspectionAdmissionDenial::CurrentAuthorization(_)
                | InspectionAdmissionDenial::Capability(_)
                | InspectionAdmissionDenial::Scope(_)
                | InspectionAdmissionDenial::Security(_)
                | InspectionAdmissionDenial::Governance(_)
                | InspectionAdmissionDenial::FacetDenied
                | InspectionAdmissionDenial::DiagnosticAdmission(_)
                | InspectionAdmissionDenial::ComparisonParameters(_)
                | InspectionAdmissionDenial::Connection(_)
                | InspectionAdmissionDenial::MissingOriginalProjection
                | InspectionAdmissionDenial::RichSource(_)
                | InspectionAdmissionDenial::Rich(_)
                | InspectionAdmissionDenial::Comparison(_)
                | InspectionAdmissionDenial::DiagnosticContract(_)
                | InspectionAdmissionDenial::DiagnosticPreparation(_)
                | InspectionAdmissionDenial::Target(_)
                | InspectionAdmissionDenial::Storage(_)
                | InspectionAdmissionDenial::Plan(_)
                | InspectionAdmissionDenial::Session(_)
                | InspectionAdmissionDenial::Read(_)
                | InspectionAdmissionDenial::Terminal(_)
                | InspectionAdmissionDenial::Report(_) => None,
            },
            InspectionCause::Unavailable
            | InspectionCause::Advancement(_)
            | InspectionCause::Selection(_)
            | InspectionCause::Binding(_)
            | InspectionCause::Principal(_)
            | InspectionCause::Scope(_)
            | InspectionCause::Query(_) => None,
        }
    }
}

impl std::fmt::Debug for WorthQueryApplicationInspectionDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Report descriptions are owner-authored and omit protected payloads.
        let mut debug = f.debug_struct("WorthQueryApplicationInspectionDenial");
        debug.field("kind", &self.kind());
        if let Some(cause) = self.report_cause() {
            debug.field("cause", &cause.report_code());
        } else if let Some(cause) = self.producer_output_refusal() {
            debug.field("cause", &cause);
        } else if let Some(cause) = self.producer_connection_refusal() {
            debug.field("cause", &cause);
        }
        debug.finish_non_exhaustive()
    }
}

#[cfg(test)]
mod projection_tests;

mod court_doors_for_test;
#[cfg(test)]
mod incarnation_projection_tests {
    use super::*;
    use worth_query_execution_contracts::facade::{
        WorthQueryOperationAuthorizationDenialKind as Kind,
        WorthQueryOperationAuthorizationRefusalKind as Refusal,
    };
    use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial as Denial;
    #[test]
    fn stale_disclosure_is_distinct_from_foreign_runtime_in_public_inspection_stop_kind() {
        // Error metadata only: no capability, runtime or Home is fabricated.
        for (cause, expected) in [
            (
                Refusal::StaleIncarnation,
                WorthQueryApplicationInspectionStopKind::StaleIncarnation,
            ),
            (
                Refusal::ForeignRuntime,
                WorthQueryApplicationInspectionStopKind::Admission,
            ),
        ] {
            let denied = WorthQueryApplicationInspectionDenial::new(
                InspectionCause::Admission(InspectionAdmissionDenial::Capability(Denial::new(
                    Kind::Refused(cause),
                    "disclosure",
                ))),
                None,
            );
            assert_eq!(denied.kind(), expected);
        }
    }
}
#[cfg(test)]
#[path = "stop_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

mod denial_report;
