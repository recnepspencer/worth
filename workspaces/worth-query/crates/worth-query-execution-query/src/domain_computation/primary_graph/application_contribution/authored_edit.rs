//! Authored stages share the ordinary mutation protocol and one Native candidate.
use crate::domain_computation::primary_graph::{
    MutationHandlerExecutionDenial, WorthQueryAdmittedApplicationOperation,
    WorthQueryApplicationCommitOutcome, WorthQueryApplicationCommitReceipt,
    WorthQueryApplicationIdempotencyBinding, WorthQueryOutputDemandDenial,
    WorthQueryOutputDemandDenialKind, WorthQueryPrimaryGraphApplicationRuntime,
};
use std::any::Any;
use std::sync::Arc;
use worth_query_declaration::facade::application_operation::{
    ApplicationEditStageIdentity, ApplicationMutationBinding, ApplicationMutationScopeBinding,
};
use worth_query_declaration::facade::application_program::WorthQueryApplicationOutputDemand;
use worth_query_execution_lineage::facade::handler_outcome::{
    HandlerExecutionDenial, HandlerResult,
};
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;
use worth_query_installation::facade::ApplicationSchema;
mod admission;
mod capture;
mod dag;
mod dependencies;
mod discovery;
pub use discovery::{AuthoredStageDiscovery, AuthoredStageImage};
mod envelope;
mod envelope_admission;
mod execution;
mod execution_core;
mod planning;
mod positioned;
pub use dependencies::DeclaredQueryRead;
pub(in crate::domain_computation::primary_graph::application_contribution) use dependencies::{
    managed_reads, ProducerDependencyScopes,
};
pub use envelope::{
    with_resolved_edit_envelope, AuthoredEnvelopeResolution, AuthoredEnvelopeResolutionDenial,
    UnseenAuthoredEnvelope,
};
mod results;
mod stage_encoding_denial;
pub use admission::AuthoredEditStageAdmission;
pub(in crate::domain_computation::primary_graph) use capture::AuthoredEditStageExecutor;
pub use capture::CapturedAuthoredEditStage;
pub use dag::{
    order_authored_stages, DeclaredEditDependency, DeclaredEditOrderRefusal,
    DeclaredEditParticipant, DeclaredEditReadScope, DeclaredEditScopeCycle, DeclaredEditStage,
};
pub use results::{
    AuthoredStageExecutionCause, AuthoredStageExecutionDenial, AuthoredStageRun,
    AuthoredStageRunSlot, RetainedAuthoredStageResult,
};

pub type AuthoredEditStageOperation<S, B> =
    WorthQueryAdmittedApplicationOperation<
        S,
        <B as ApplicationMutationBinding<S>>::Operation,
        <B as ApplicationMutationBinding<S>>::Input,
        <<B as ApplicationMutationBinding<S>>::ScopeBinding as ApplicationMutationScopeBinding<
            S,
        >>::Scope,
    >;

/// Publication supplies genuine C authorization. This carrier grants nothing
/// beyond the admitted operation it owns.
pub struct AuthoredEditStageContext<'a, 'run, 'phase, S> {
    pub(in crate::domain_computation::primary_graph) phase:
        &'run WorthQueryAdvancementPhase<'phase>,
    pub(in crate::domain_computation::primary_graph) application:
        &'a WorthQueryPrimaryGraphApplicationRuntime<S>,
    pub outer_application: Option<&'a (dyn Any + Send + Sync)>,
}
impl<'a, S> AuthoredEditStageContext<'a, '_, '_, S> {
    pub fn phase(&self) -> &WorthQueryAdvancementPhase<'_> {
        self.phase
    }
    pub fn application(&self) -> &WorthQueryPrimaryGraphApplicationRuntime<S> {
        self.application
    }
    pub fn outer_application(&self) -> Option<&'a (dyn Any + Send + Sync)> {
        self.outer_application
    }
}

/// Publication reports a failed genuine admission with its nominal stage subject.
pub fn stage_admission_refusal<S: ApplicationSchema, B: ApplicationMutationBinding<S>>(
    _access: &worth_query_execution_contracts::facade::WorthQueryProgramPublicationAccess,
    ordinal: usize,
    cause: impl worth_execution::report::Reportable + Send + Sync,
) -> WorthQueryOutputDemandDenial {
    WorthQueryOutputDemandDenial::new(
        WorthQueryOutputDemandDenialKind::AuthoredStageRefused {
            ordinal,
            binding: B::IDENTITY,
        },
        "authored stage admission",
    )
    .with_authored_stage_cause(cause)
}
