use crate::domain_computation::primary_graph::application_checkpoint::facts::FactSequence;
use std::collections::BTreeMap;

use worth_relational::facade::transactions::EntityReference;

use super::effect_program::WorthQueryApplicationRealizedEffect;
use super::effect_validation::{canonical_key, denial};
use super::elevation_lifecycle_effects::lifecycle_effects_are_exact;
use super::elevation_lifecycle_emission::append_lifecycle_emission;
use super::elevation_lifecycle_facts::{
    lifecycle_facts_are_exact, LifecycleFactSelection, WorthQueryElevationLifecycleFactExpectation,
    WorthQueryExpectedLifecycleRelation,
};
use super::{
    WorthQueryApplicationEffectProgram, WorthQueryCompleteApplicationReadSet,
    WorthQueryProjectedApplicationMutation,
};
use crate::domain_computation::application_contract_admission::{
    application_contract_exactly_matches_program_targets, graph_reads_exactly_match_targets,
};
use crate::domain_computation::authorization::WorthQueryElevationApprovalBinding;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

super::governance_materialization::governance_program! {
    /// Exact approval mutation derived from Query-owned lifecycle authority.
    ///
    /// Callers cannot construct this wrapper or choose its status, approver, or
    /// relation effects. Query derives them after re-observing the requested state.
    WorthQueryElevationApprovalProgram
}

impl<Schema, Operation, Input, Scope>
    WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >
{
    pub fn materialize_elevation_approval_program(
        self,
    ) -> Result<
        WorthQueryElevationApprovalProgram<Schema, Operation, Input, Scope>,
        WorthQueryApplicationAttemptDenial,
    > {
        let binding = self
            .admission
            .elevation_approval_binding()
            .ok_or_else(|| transition_required(self.admission.operation()))?;
        validate_installed_contract(binding, &self)?;
        validate_lifecycle_facts(binding, &self.core.facts)?;
        let mut effects = approval_effects(binding)?;
        append_lifecycle_emission(
            &mut effects,
            binding.lifecycle_effect(),
            self.admission.operation(),
        )?;
        let program = self.materialize_governance_program(effects);
        validate_elevation_approval_program(&program)?;
        Ok(WorthQueryElevationApprovalProgram { program })
    }
}

pub fn validate_elevation_approval_program<Schema, Operation, Input, Scope>(
    program: &WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let binding = program
        .read_set
        .admission
        .elevation_approval_binding()
        .ok_or_else(|| transition_required(program.read_set.admission.operation()))?;
    validate_installed_contract(binding, &program.read_set)?;
    validate_lifecycle_facts(binding, &program.read_set.core.facts)?;
    let expected = approval_effects(binding)?;
    if lifecycle_effects_are_exact(
        &program.core.effects,
        &expected,
        2,
        binding.lifecycle_effect(),
    ) {
        Ok(())
    } else {
        Err(program_mismatch(program.read_set.admission.operation()))
    }
}

fn validate_installed_contract<Schema, Operation, Input, Scope>(
    binding: &WorthQueryElevationApprovalBinding,
    read_set: &WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let contracts = read_set.admission.allowed_graph_contract();
    if graph_reads_exactly_match_targets(contracts.graph_reads(), binding.required_decision_reads())
        && application_contract_exactly_matches_program_targets(
            contracts,
            binding.required_program_targets(),
        )
    {
        Ok(())
    } else {
        Err(program_mismatch("elevation approval operation contract"))
    }
}

fn validate_lifecycle_facts(
    binding: &WorthQueryElevationApprovalBinding,
    facts: &(impl FactSequence + ?Sized),
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let requested = binding.requested();
    if lifecycle_facts_are_exact(
        facts,
        WorthQueryElevationLifecycleFactExpectation::for_request(
            requested,
            LifecycleFactSelection {
                elevation: binding.elevation(),
                review: binding.review(),
                approver: WorthQueryExpectedLifecycleRelation::Absent,
                status: requested.requested_status(),
                absent_fields: &[],
                approver_relation: binding.approver_relation(),
                reviewer_relation: binding.reviewer_relation(),
            },
        ),
    ) {
        Ok(())
    } else {
        Err(program_mismatch("requested elevation lifecycle facts"))
    }
}

fn approval_effects(
    binding: &WorthQueryElevationApprovalBinding,
) -> Result<Vec<WorthQueryApplicationRealizedEffect>, WorthQueryApplicationAttemptDenial> {
    let fields = BTreeMap::from([(
        binding.status_field().clone(),
        binding.approved_status().clone(),
    )]);
    let key = canonical_key(
        binding.requested().elevation_key().to_owned(),
        "elevation approval",
    )?;
    Ok(vec![
        WorthQueryApplicationRealizedEffect::UpdateEntity {
            entity: binding.elevation_entity().to_owned(),
            entity_id: binding.elevation(),
            fields,
        },
        WorthQueryApplicationRealizedEffect::CreateRelation {
            fields: Default::default(),
            kind: binding.approver_relation(),
            key,
            from: EntityReference::Existing(binding.approver()),
            to: EntityReference::Existing(binding.elevation()),
        },
    ])
}

fn transition_required(subject: impl Into<String>) -> WorthQueryApplicationAttemptDenial {
    denial(
        WorthQueryApplicationAttemptDenialKind::ElevationTransitionRequired,
        subject,
    )
}

fn program_mismatch(subject: impl Into<String>) -> WorthQueryApplicationAttemptDenial {
    denial(
        WorthQueryApplicationAttemptDenialKind::ElevationApprovalProgramMismatch,
        subject,
    )
}
