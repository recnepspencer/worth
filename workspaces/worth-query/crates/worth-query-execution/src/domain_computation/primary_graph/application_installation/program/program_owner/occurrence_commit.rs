//! The one program-gated commit path both owners share.
//!
//! Membership is checked against what the owner presents; activation is
//! checked against what the occurrence carries. Both must agree before any
//! effect is prepared, so a handle onto a rostered peer program cannot commit
//! on an occurrence that never activated it.

use crate::domain_computation::primary_graph::WorthQueryAdvancementDenialCommitExt as _;
use crate::equality_type_id::EqualityTypeId as TypeId;
use crate::facade::primary_graph::CommitPlan;
use worth_query_execution_attempt::facade::ports::EffectProgramMethodsInternalPort as _;

use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

use worth_query_declaration::facade::application_operation::{
    ApplicationMutationBinding, ApplicationMutationScopeBinding,
};
use worth_query_installation::facade::ApplicationSchema;

use super::{program_required, ApplicationCommitCausality, WorthQueryProgramOwner};
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitOutcome,
    WorthQueryApplicationEffectProgram, WorthQueryApplicationIdempotencyBinding,
    WorthQueryApplicationRetainedCommitOutcome,
};

type ActionProgram<Schema, Binding> = WorthQueryApplicationEffectProgram<
    Schema,
    <Binding as ApplicationMutationBinding<Schema>>::Operation,
    <Binding as ApplicationMutationBinding<Schema>>::Input,
    <<Binding as ApplicationMutationBinding<Schema>>::ScopeBinding as ApplicationMutationScopeBinding<
        Schema,
    >>::Scope,
>;

pub(super) fn commit_program_action<Schema, Binding, Owner>(
    phase: &WorthQueryAdvancementPhase<'_>,

    owner: &Owner,
    program: ActionProgram<Schema, Binding>,
    causality: ApplicationCommitCausality,
    expected_head: Option<&worth_query_execution_contracts::facade::WorthQueryExpectedHead>,
    idempotency: WorthQueryApplicationIdempotencyBinding,
    allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
) -> WorthQueryApplicationCommitOutcome
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
    Binding::Input: Clone + Send + Sync + 'static,
    Owner: WorthQueryProgramOwner<Schema> + ?Sized,
{
    let execution = match execution_request_for(phase, &owner.owned_runtime().inner.product_runtime)
    {
        Ok(execution) => execution,
        Err(cause) => {
            return worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::from(
                cause,
            )
            .into_commit_outcome()
        }
    };
    let binding = TypeId::of::<Binding>();
    if !owner.owns_action(binding.into_external()) {
        return WorthQueryApplicationCommitOutcome::Denied(program_required());
    }
    if owner.owns_output_source(binding.into_external()) {
        return WorthQueryApplicationCommitOutcome::Denied(
            WorthQueryApplicationCommitDenial::required_output_preparation_missing(
                Binding::IDENTITY,
            ),
        );
    }
    if !program.matches_workflow_authority_binding::<Binding>(&idempotency) {
        return WorthQueryApplicationCommitOutcome::Denied(
            WorthQueryApplicationCommitDenial::workflow_authority_required(),
        );
    }
    let runtime = owner.owned_runtime();
    let Some(support) = runtime.installed_program_support() else {
        return WorthQueryApplicationCommitOutcome::Denied(program_required());
    };
    let presented = match support.present_for_commit(owner.owned_revision()) {
        Ok(presented) => presented,
        Err(denial) => return WorthQueryApplicationCommitOutcome::Denied(denial),
    };
    let plan = CommitPlan::ordinary(idempotency)
        .within_request(phase, &execution)
        .for_program_action(&presented)
        .causality(causality);
    let plan = match expected_head {
        Some(expected) => plan.at_expected_head(expected),
        None => plan,
    };
    runtime.compare_and_commit(program, plan, allocation_policy)
}

pub(super) fn commit_program_action_retained<Schema, Binding, Owner>(
    phase: &WorthQueryAdvancementPhase<'_>,

    owner: &Owner,
    program: ActionProgram<Schema, Binding>,
    idempotency: WorthQueryApplicationIdempotencyBinding,
    allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
) -> WorthQueryApplicationRetainedCommitOutcome
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
    Binding::Input: Clone + Send + Sync + 'static,
    Owner: WorthQueryProgramOwner<Schema> + ?Sized,
{
    let outcome = commit_program_action::<Schema, Binding, Owner>(
        phase,
        owner,
        program.with_client_observation(),
        ApplicationCommitCausality::Ordinary,
        None,
        idempotency,
        allocation_policy,
    );
    owner.owned_runtime().inner.retained_commit_outcome(outcome)
}
