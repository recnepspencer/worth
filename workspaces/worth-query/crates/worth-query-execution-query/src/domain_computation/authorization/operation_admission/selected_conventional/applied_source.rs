//! Exact D scope presence extends the same C conventional authorization owner.
use super::*;
use crate::domain_computation::primary_graph::shared_request_basis::SharedSelectedProductOperation;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationEntityIdentity, WorthQuerySelectedProductOperation,
};
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_relational::facade::runtime::{
    RelationalAppliedCandidateReadIdentity, RelationalPinnedRead,
};
pub enum SelectedMutationScope<'a, 'selected, 'runtime, S, E> {
    Issued(&'a WorthQueryIssuedSelectedScope<'selected, 'runtime, S, E>),
    Applied {
        identity: &'a WorthQueryApplicationEntityIdentity<S, E>,
        before: &'a RelationalPinnedRead,
        candidate: &'a RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    },
}
impl<S: ApplicationSchema, E> SelectedMutationScope<'_, '_, '_, S, E> {
    pub fn scope(&self) -> &WorthQueryApplicationEntityIdentity<S, E> {
        match self {
            Self::Issued(scope) => scope.scope(),
            Self::Applied { identity, .. } => identity,
        }
    }
    pub fn admits_selection(
        &self,
        selected: &WorthQuerySelectedProductOperation<'_, S>,
        request: &WorthQueryRequestScope,
    ) -> bool {
        match self {
            Self::Issued(scope) => {
                std::ptr::eq(scope.selected(), selected) && scope.request().same_request(request)
            }
            Self::Applied { candidate, .. } => {
                candidate
                    .candidate_identity()
                    .proposal()
                    .branch_observation()
                    == selected.product().relational_basis().reference()
            }
        }
    }
}
pub fn authorize_applied_control_mutation_on_selected<S, B, E>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    current_product: &SharedSelectedProductOperation<WorthQuerySelectedProductOperation<'_, S>>,
    current: &WorthQueryCurrentRetainedMutationBinding<'_, S, B>,
    prepared: &WorthQueryPreparedApplicationOperationGraphWork,
    principal: &WorthQueryIssuedSelectedPrincipal<'_, '_, S, B::Principal, B::PrincipalIdentity>,
    scope: &WorthQueryApplicationEntityIdentity<S, E>,
    before: &RelationalPinnedRead,
    candidate: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    request: &WorthQueryRequestScope,
) -> Result<
    WorthQueryAdmittedApplicationOperation<S, B::Operation, B::Input, E>,
    SelectedConventionalAdmissionStop,
>
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
    E: ApplicationEntityMarkerIdentity<S>,
    B::ScopeBinding: ApplicationMutationScopeBinding<S, Scope = E>,
{
    authorize_mutation_products(
        execution,
        runtime,
        current_product,
        current,
        prepared,
        principal,
        SelectedMutationScope::Applied {
            identity: scope,
            before,
            candidate,
        },
        request,
    )
}
