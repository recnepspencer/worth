//! Pure source-query observation stop enums.

use super::{
    WorthQueryAdmittedOneShotStop, WorthQueryApplicationQueryAdmissionDenial,
    WorthQuerySourceExpectationDenial,
};
use std::sync::Arc;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SourceQueryObservationStop {
    CurrentControl(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial),
    ManagedIndex(Arc<super::managed_index::WorthQueryManagedIndexDenial>),
    Installation(worth_query_installation::facade::WorthQueryApplicationQueryInstallationDenial),
    Principal(crate::domain_computation::primary_graph::WorthQueryPrincipalResolutionDenial),
    Scope(crate::domain_computation::primary_graph::WorthQueryEntityResolutionDenial),
    Admission(WorthQueryApplicationQueryAdmissionDenial),
    Preparation {
        phase: SourceQueryPreparationPhase,
        cause: WorthQueryApplicationQueryAdmissionDenial,
    },
    Read(WorthQueryAdmittedOneShotStop),
    Basis(crate::domain_computation::primary_graph::application_query::basis_retention_stop::SelectedQueryBasisRetentionStop),
    Missing,
    Ambiguous,
    ForeignClosure,
    SourceFacts(WorthQuerySourceExpectationDenial),
}

impl From<WorthQuerySourceExpectationDenial> for SourceQueryObservationStop {
    fn from(cause: WorthQuerySourceExpectationDenial) -> Self {
        Self::SourceFacts(cause)
    }
}

impl SourceQueryObservationStop {
    /// Authorized model-result outcomes retain the handler's existing semantics.
    pub fn is_control_refusal(&self) -> bool {
        use crate::domain_computation::primary_graph::WorthQueryApplicationOneShotDenialKind as Read;
        use crate::domain_computation::primary_graph::WorthQueryApplicationQueryAdmissionDenialKind as Admission;
        use SourceQueryObservationStop as Stop;
        match self {
            Stop::CurrentControl(_)
            | Stop::ManagedIndex(_)
            | Stop::Principal(_)
            | Stop::Scope(_)
            | Stop::Basis(_) => true,
            Stop::Admission(stop) | Stop::Preparation { cause: stop, .. } => matches!(
                stop.kind(),
                Admission::Authorization(_)
                    | Admission::StalePrincipal
                    | Admission::StaleScope
                    | Admission::ForeignPrincipal
                    | Admission::ForeignScope
                    | Admission::StaleBasis
                    | Admission::Cancelled
                    | Admission::DeadlineExceeded
                    | Admission::ExecutionRequest(_)
                    | Admission::ActiveSnapshotCapacityExhausted { .. }
                    | Admission::SnapshotIdentityExhausted
                    | Admission::RetentionCapacityExhausted
                    | Admission::RetentionIdentityExhausted
                    | Admission::ReadmissionPreparationMemoryExhausted
                    | Admission::WorkLimitExceeded
                    | Admission::CanonicalWorkDenied
                    | Admission::GraphWorkAdmissionUnavailable
                    | Admission::DisclosureGovernanceRequired
                    | Admission::DisclosureAuthorizationMismatch
                    | Admission::InternalComputationDenied
            ),
            Stop::Read(WorthQueryAdmittedOneShotStop::Execution(stop)) => matches!(
                stop.kind(),
                Read::Authorization(_)
                    | Read::StalePrincipal
                    | Read::StaleScope
                    | Read::Cancelled
                    | Read::DeadlineExceeded
                    | Read::ExecutionRequest(_)
                    | Read::ActiveSnapshotCapacityExhausted { .. }
                    | Read::SnapshotIdentityExhausted
                    | Read::RetentionCapacityExhausted
                    | Read::RetentionIdentityExhausted
                    | Read::WorkLimitExceeded
                    | Read::ResultBufferLimitExceeded
                    | Read::SourceIdentityExhausted
                    | Read::SourceObservationAllocation { .. }
            ),
            Stop::Read(_) => true,
            Stop::SourceFacts(stop) => {
                stop.execution_denial().is_some() || stop.retention_interruption().is_some()
            }
            Stop::Missing | Stop::Ambiguous | Stop::ForeignClosure | Stop::Installation(_) => false,
        }
    }

    #[doc(hidden)]
    pub fn is_control_refusal_for_test(&self) -> bool {
        self.is_control_refusal()
    }
}

impl std::fmt::Display for SourceQueryObservationStop {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::CurrentControl(_) => "source query control refused",
            Self::ManagedIndex(_) => "source query managed index refused",
            Self::Installation(_) => "source query installation refused",
            Self::Principal(_) => "source query principal refused",
            Self::Scope(_) => "source query scope refused",
            Self::Admission(_) => "source query admission refused",
            Self::Preparation { .. } => "source query preparation refused",
            Self::Read(_) => "source query read refused",
            Self::Basis(_) => "source query basis refused",
            Self::Missing => "source query output missing",
            Self::Ambiguous => "source query output ambiguous",
            Self::ForeignClosure => "source query belongs to another closure",
            Self::SourceFacts(_) => "source query facts refused",
        };
        output.write_str(message)
    }
}

impl std::error::Error for SourceQueryObservationStop {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Installation(cause) => Some(cause),
            Self::Scope(cause) => Some(cause),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceQueryPreparationPhase {
    Parameters,
    Permission,
    Session,
}
