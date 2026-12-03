use crate::domain_computation::primary_graph as graph;
use graph::application_attempt::provider_execution::outcome::{
    progression_from_authorization_denial, WorthQueryProviderProgressionOutcome,
};
use graph::application_attempt::WorthQueryApplicationCommitDenialStage as DenialStage;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;

#[derive(Clone, Copy, Eq, PartialEq)]
struct ObservedSecurityHead {
    lifecycle_incarnation: worth_runtime_world::facade::ProductBranchIncarnation,
    reference_generation: worth_runtime_world::facade::ProductBranchReferenceGeneration,
    selected_commit: worth_runtime_world::facade::CompositeCommitIdentity,
}

/// The one commit authorization of a held branch commit lane: it borrows the
/// lane's coordination and the attempt's admission, so it cannot outlive them.
pub struct HeldCommitAuthorization<'a, Schema, Operation, Input, Scope> {
    authorization:
        crate::domain_computation::authorization::WorthQueryApplicationCommitAuthorization<
            'a,
            'a,
            Schema,
            Operation,
            Input,
            Scope,
        >,
    /// Live head of the authorization branch observed before the first in-lane
    /// authorization succeeded; `None` forces readmission at later answer
    /// points (capability/time-sampled bases, workflow approvals, or
    /// guarded/separate-control security bases).
    reusable_security_head: Option<ObservedSecurityHead>,
}

impl<'a, Schema, Operation, Input, Scope>
    HeldCommitAuthorization<'a, Schema, Operation, Input, Scope>
{
    pub fn inspect<Outcome>(
        &self,
        inspection: impl FnOnce() -> Outcome,
    ) -> Result<
        Outcome,
        crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial,
    > {
        self.authorization.inspect(inspection)
    }

    pub(super) fn govern<Subject, Outcome>(
        self,
        subject: Subject,
        transition: impl FnOnce(Subject) -> Outcome,
    ) -> Result<
        Outcome,
        (
            Subject,
            crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial,
        ),
    > {
        self.authorization.govern(subject, transition)
    }
}

fn reusable_security_head<Schema, Operation, Input, Scope>(
    authority: &super::super::WorthQueryApplicationCommitProgressionAuthority<
        '_,
        '_,
        Schema,
        Operation,
        Input,
        Scope,
    >,
) -> Option<ObservedSecurityHead>
where
    Schema: worth_query_installation::facade::ApplicationSchema,
{
    let commit_authorization = authority.authorization.authorization();
    if !matches!(
        commit_authorization.commit_basis(),
        crate::domain_computation::authorization::WorthQueryCommitAuthorizationBasis::Observed { .. }
    ) || commit_authorization.workflow_approval_authority().is_some()
    {
        return None;
    }
    let graph_work = authority.admission().graph_work();
    let mutation_product = graph_work.mutation_product()?;
    let security_product = graph_work.authorization_product()?;
    if security_product.current_security_guard().is_some()
        || security_product.observation().branch_identity()
            != mutation_product.observation().branch_identity()
        || security_product.observation().lifecycle_incarnation()
            != mutation_product.observation().lifecycle_incarnation()
    {
        return None;
    }
    authority
        .application()
        .runtime
        .product_runtime
        .with_product_observation(
            security_product.observation().branch_identity(),
            |current| {
                Ok(ObservedSecurityHead {
                    lifecycle_incarnation: current.lifecycle_incarnation(),
                    reference_generation: current.reference_generation(),
                    selected_commit: *current.selected_commit(),
                })
            },
        )
        .ok()
}

/// Mints the held lane's commit authorization once, before any in-lane read.
/// Captures the authorization branch's live head beforehand so later answer
/// points only reuse this proof when the basis is purely observed and that head
/// has not moved (e.g., via an uncoupled merge/patch or other non-lane writer).
pub fn authorize_held_commit<'a, Schema, Operation, Input, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    authority: &super::super::WorthQueryApplicationCommitProgressionAuthority<
        'a,
        '_,
        Schema,
        Operation,
        Input,
        Scope,
    >,
) -> Result<
    HeldCommitAuthorization<'a, Schema, Operation, Input, Scope>,
    WorthQueryProviderProgressionOutcome,
>
where
    Schema: worth_query_installation::facade::ApplicationSchema,
{
    let head_before = reusable_security_head(authority);
    let authorization = authority
        .authorization
        .authorize_application_commit(
            execution,
            authority.application(),
            authority.admission(),
            authority.coordination(),
        )
        .map_err(|denial| {
            progression_from_authorization_denial(denial, DenialStage::DecisionReadSet)
        })?;
    Ok(HeldCommitAuthorization {
        authorization,
        reusable_security_head: head_before,
    })
}

/// Re-runs commit authorization whenever the basis can move while the lane is
/// held: capability bases and workflow approvals sample trusted calendar time,
/// guarded/separate-control security products are not locked by this lane, and
/// non-lane branch publications can advance the branch's live head. `None`
/// means the held proof stands (its `govern`/`inspect` still rechecks request
/// lapse and cancellation).
pub fn readmit_if_basis_can_move<'a, Schema, Operation, Input, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    authority: &super::super::WorthQueryApplicationCommitProgressionAuthority<
        'a,
        '_,
        Schema,
        Operation,
        Input,
        Scope,
    >,
    held: &HeldCommitAuthorization<'a, Schema, Operation, Input, Scope>,
) -> Option<
    Result<
        HeldCommitAuthorization<'a, Schema, Operation, Input, Scope>,
        WorthQueryProviderProgressionOutcome,
    >,
>
where
    Schema: worth_query_installation::facade::ApplicationSchema,
{
    if held
        .reusable_security_head
        .is_some_and(|authorized| reusable_security_head(authority) == Some(authorized))
    {
        return None;
    }
    Some(authorize_held_commit(execution, authority))
}
