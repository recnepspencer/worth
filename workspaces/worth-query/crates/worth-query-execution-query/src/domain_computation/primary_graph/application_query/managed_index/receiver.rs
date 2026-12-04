//! Binding-aware one-shot entry; ordinary queries keep their existing engine.
use super::{
    denial::{
        ReceiverCause, WorthQueryManagedIndexDenial as Denial,
        WorthQueryManagedIndexRefusal as Refusal,
    },
    execution::ProviderExecutionDenial,
};
use std::sync::Arc;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::{
    application_query::{ApplicationQueryBinding, ApplicationQueryScopeBinding},
    application_schema::{ApplicationSchema, ApplicationStructuredValueBinding},
};
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_installation::facade::WorthQueryInstalledApplicationQueryBinding;

use crate::domain_computation::primary_graph::application_query::one_shot;
use crate::domain_computation::primary_graph::application_query::read_execution;

use crate::domain_computation::primary_graph::application_query::WorthQueryAdmittedApplicationQueryPlan;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationOneShotResult;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationProjection;
use crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

mod context;
mod eviction;
mod fold;
mod lifecycle;
pub mod watch;
pub use watch::{
    WorthQueryManagedIndexWatch, WorthQueryManagedIndexWatchOutcome,
    WorthQueryManagedIndexWatchUpdate,
};

pub type ResultValue<S, B> =
    <<B as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
pub type BoundPlan<'a, S, B> = WorthQueryAdmittedApplicationQueryPlan<
    'a, S, <B as ApplicationQueryBinding<S>>::Query,
    <<B as ApplicationQueryBinding<S>>::ParameterBinding as ApplicationStructuredValueBinding>::Value,
    ResultValue<S, B>, <B as ApplicationQueryBinding<S>>::Principal,
    <B as ApplicationQueryBinding<S>>::PrincipalIdentity,
    <<B as ApplicationQueryBinding<S>>::ScopeBinding as ApplicationQueryScopeBinding<S>>::Scope,
>;
enum ManagedParentCapture {
    None,
    Watch,
}
struct ManagedParentRead<'plan, S: ApplicationSchema, B: ApplicationQueryBinding<S>> {
    plan: BoundPlan<'plan, S, B>,
    kernel: read_execution::RawNonLiveKernelOutcome,
    authorization: super::super::WorthQueryApplicationAuthorizationWorkEvidence,
    proof: crate::domain_computation::provider_session::WorthQuerySessionGraphReadProof,
    selection: Option<super::selection::MaintainedWatchSelection>,
}

mod coordination;
