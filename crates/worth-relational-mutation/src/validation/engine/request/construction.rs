use super::InvariantPreparationControl;
use crate::authority::commit::semantic_plan::meaning::RelationalSemanticPlan;
use std::collections::BTreeMap;
use worth_relational_contracts::internal_port::transactions::data::outcomes::plan_artifacts::MergedCommitPlan;
use worth_relational_contracts::internal_port::validation::data::contracts::InvariantPlanContract;

use super::relation_integrity_scopes::prepare_relation_integrity_scopes;
use super::InvariantExecutionRequest;
use crate::validation::engine::{InvariantObservation, InvariantRequestProfile};

#[cfg(test)]
impl<'state> InvariantExecutionRequest<'state> {
    pub(crate) fn from_profile_with_contract<'runtime>(
        profile: InvariantRequestProfile,
        view: &crate::validation::engine::InvariantRuntimeView<'runtime>,
        observation: InvariantObservation<'state>,
        version_id: worth_relational_contracts::internal_port::identity::data::primitives::VersionId,
        merged_plan: Option<&'state MergedCommitPlan>,
        plan_contract: Option<InvariantPlanContract>,
    ) -> Self
    where
        'runtime: 'state,
    {
        let backing = worth_harness::facade::execution_fixture::serial_request();
        let execution = worth_execution::ExecutionRequest::serial(&backing);
        Self::from_profile_with_contract_at_current_version(
            &execution,
            profile,
            view,
            observation,
            version_id,
            view.current_version_id(),
            merged_plan,
            plan_contract,
            &InvariantPreparationControl::uninterrupted_proposal_validation(),
        )
        .expect("uninterrupted System scope preparation")
    }
}

impl<'state> InvariantExecutionRequest<'state> {
    pub fn from_profile_with_contract_at_current_version<'runtime>(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        profile: InvariantRequestProfile,
        runtime: &crate::validation::engine::InvariantRuntimeView<'runtime>,
        observation: InvariantObservation<'state>,
        version_id: worth_relational_contracts::internal_port::identity::data::primitives::VersionId,
        current_version_id: worth_relational_contracts::internal_port::identity::data::primitives::VersionId,
        merged_plan: Option<&'state MergedCommitPlan>,
        plan_contract: Option<InvariantPlanContract>,
        control: &InvariantPreparationControl<'_, '_>,
    ) -> Result<
        Self,
        worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::TransactionCommitError,
    >{
        Self::from_semantic_plan(
            execution,
            profile,
            runtime,
            observation,
            version_id,
            current_version_id,
            merged_plan.map(RelationalSemanticPlan::Mutation),
            plan_contract,
            control,
        )
    }

    pub(crate) fn from_semantic_plan<'runtime>(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        profile: InvariantRequestProfile,
        runtime: &crate::validation::engine::InvariantRuntimeView<'runtime>,
        observation: InvariantObservation<'state>,
        version_id: worth_relational_contracts::internal_port::identity::data::primitives::VersionId,
        current_version_id: worth_relational_contracts::internal_port::identity::data::primitives::VersionId,
        semantic_plan: Option<RelationalSemanticPlan<'state>>,
        plan_contract: Option<InvariantPlanContract>,
        control: &InvariantPreparationControl<'_, '_>,
    ) -> Result<
        Self,
        worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::TransactionCommitError,
    >{
        control.check()?;
        debug_assert!(
            /* Proof: Request construction is private to the invariant planner, which selects each profile by supports_observation before building its packet. Unsupported registrations are refused at runtime construction. */
            profile.supports_observation(observation.kind()),
            "invariant profile {:?} does not support {:?} observation",
            profile,
            observation.kind(),
        );
        let runtime_policy = crate::validation::engine::policy::RelationalInvariantRuntime::resolve(
            profile,
            crate::validation::engine::policy::derive_invariant_context(runtime),
        );
        let consumed_groups = profile.consumed_groups();
        let applicable_groups = plan_contract
            .map(|contract| contract.selected_groups().intersection(consumed_groups))
            .unwrap_or(consumed_groups);
        let relation_scope_requirements =
            relation_scope_requirements_for(runtime, profile, control)?;
        // The boundary prefix already judged the business before-image. The
        // remaining families traverse the completed physical candidate, including
        // created endpoints and Native aggregate records.
        let scope_state = if profile == InvariantRequestProfile::ProposedState {
            observation.enforcement_partition_access()
        } else {
            observation.committed_partition_access()
        };
        let relation_integrity_scopes = if relation_scope_requirements.is_empty() {
            use crate::contracts::transactions::data::outcomes::transaction_commit_error::{
                TransactionCommitError, TransactionCommitErrorOwnerPort as _,
            };
            control.check()?;
            crate::contracts::execution::request_custody::check_request(execution)
                .map_err(|cause| TransactionCommitError::execution(cause.into()))?;
            None
        } else {
            super::scope_admission::prepare(execution, |admit| {
                prepare_relation_integrity_scopes(
                    semantic_plan,
                    runtime.rejudges_home_target(),
                    super::relation_integrity_scopes::RelationScopeState {
                        current: super::super::state_view::InvariantStateView::new(
                            scope_state,
                            version_id,
                        ),
                        predecessor: super::super::state_view::InvariantStateView::new(
                            observation
                                .before_image_partition_access()
                                .unwrap_or(scope_state),
                            observation.before_image_version_id(current_version_id),
                        ),
                        candidate_is_applied: observation.applied_created_entities().is_some(),
                    },
                    relation_scope_requirements,
                    &runtime.performance_access(),
                    control,
                    admit,
                )
            })?
        };
        let proposal_identity = observation.proposal_identity().cloned();
        let applied_declaration_view = if profile == InvariantRequestProfile::ProposedState {
            observation.applied_declaration_view(current_version_id)
        } else {
            None
        };
        Ok(Self {
            applied_declaration_view,
            observation,
            version_id,
            current_version_id,
            checkpoint: profile.execution_point(),
            runtime_policy,
            consumed_groups,
            applicable_groups,
            plan_contract,
            semantic_plan,
            relation_integrity_scopes,
            proposal_identity,
        })
    }
}

fn relation_scope_requirements_for(
    runtime: &crate::validation::engine::InvariantRuntimeView,
    profile: InvariantRequestProfile,
    control: &InvariantPreparationControl<'_, '_>,
) -> Result<
    BTreeMap<worth_relational_contracts::internal_port::identity::data::primitives::KindId, super::RelationScopeRequirement>,
    worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::TransactionCommitError,
>{
    runtime.schema_contract_runtime.invariant_points[profile.execution_point() as usize]
        .iter()
        .filter(|registration| {
            profile != InvariantRequestProfile::ProposedState
                || registration.execution_point
                    != worth_relational_contracts::internal_port::validation::data::execution::InvariantExecutionPoint::CommitBoundary
        })
        .try_fold(BTreeMap::new(), |mut requirements, registration| {
            control.check()?;
            let Some((kind_id, requirement)) =
                super::relation_scope_requirement(&registration.rule)
            else {
                return Ok(requirements);
            };
            let entry = requirements
                .entry(kind_id)
                .or_insert_with(super::RelationScopeRequirement::default);
            entry.requires_global_evaluation |= requirement.requires_global_evaluation;
            entry.requires_visible_successors |= requirement.requires_visible_successors;
            entry.requires_affected_pairs |= requirement.requires_affected_pairs;
            entry
                .minimum_candidate_kinds
                .extend(requirement.minimum_candidate_kinds);
            entry.scan_existing_source_on_create |= requirement.scan_existing_source_on_create;
            entry.scan_existing_target_on_create |= requirement.scan_existing_target_on_create;
            entry.scan_existing_pair_on_create |= requirement.scan_existing_pair_on_create;
            entry.scan_full_on_create |= requirement.scan_full_on_create;
            Ok(requirements)
        })
}
