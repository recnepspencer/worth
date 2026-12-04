use crate::domain_computation::primary_graph::{
    WorthQueryAdmittedApplicationOperation, WorthQueryApplicationIdempotencyBinding,
    WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_execution_attempt::facade::primary_graph::application_attempt::governance_materialization::{
    GovernanceLifecycleKind, GovernanceLifecycleProgram,
};
use worth_query_execution_query::facade::primary_graph::application_attempt::provider_execution::phase::prepared::entry_custody::governance::GovernanceCommitEntrance;
use worth_query_execution_runtime::facade::{
    request_execution::WorthQueryAdvancementPhase, WorthQueryApplicationIdempotencyResolutionDenial,
};
use worth_query_installation::facade::ApplicationSchema;

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    pub fn compare_and_commit_governance<K: GovernanceLifecycleKind, O, I, E>(
        &self,
        program: GovernanceLifecycleProgram<K, S, O, I, E>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> K::Outcome
    where
        O: 'static,
        I: Clone + Send + Sync + 'static,
    {
        self.inner.compare_and_commit_governance(
            program,
            idempotency,
            GovernanceCommitEntrance::Direct,
        )
    }

    pub fn resolve_admitted_governance_replay<K: GovernanceLifecycleKind, O, I, E>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        admission: &mut WorthQueryAdmittedApplicationOperation<S, O, I, E>,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> Result<
        Option<K::Outcome>,
        (
            WorthQueryApplicationIdempotencyResolutionDenial,
            K::Predecessor,
        ),
    >
    where
        I: Clone + Send + Sync + 'static,
    {
        self.inner
            .resolve_admitted_governance_replay::<K, O, I, E>(phase, admission, idempotency)
    }
}
