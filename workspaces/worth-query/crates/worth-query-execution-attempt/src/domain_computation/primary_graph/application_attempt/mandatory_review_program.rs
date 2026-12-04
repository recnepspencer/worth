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
use crate::domain_computation::authorization::WorthQueryMandatoryReviewBinding;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

super::governance_materialization::governance_program! {
    /// The exact effect program that records the mandatory review owed after an
    /// elevation closes, ready to commit through the mandatory review lane.
    ///
    /// Built by a projected read set's `materialize_mandatory_review_program`, which
    /// derives the review effects from the review binding and checks the read facts,
    /// rather than taking effects from the caller. Commit it with
    /// `compare_and_commit_mandatory_review`.
    WorthQueryMandatoryReviewProgram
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
    pub fn materialize_mandatory_review_program(
        self,
    ) -> Result<
        WorthQueryMandatoryReviewProgram<Schema, Operation, Input, Scope>,
        WorthQueryApplicationAttemptDenial,
    > {
        let binding = self
            .admission
            .mandatory_review_binding()
            .ok_or_else(|| transition_required(self.admission.operation()))?;
        validate_installed_contract(binding, &self)?;
        validate_lifecycle_facts(binding, &self.core.facts)?;
        let mut effects = review_effects(binding)?;
        append_lifecycle_emission(
            &mut effects,
            binding.lifecycle_effect(),
            self.admission.operation(),
        )?;
        let program = self.materialize_governance_program(effects);
        validate_mandatory_review_program(&program)?;
        Ok(WorthQueryMandatoryReviewProgram { program })
    }
}

pub fn validate_mandatory_review_program<Schema, Operation, Input, Scope>(
    program: &WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let binding = program
        .read_set
        .admission
        .mandatory_review_binding()
        .ok_or_else(|| transition_required(program.read_set.admission.operation()))?;
    validate_installed_contract(binding, &program.read_set)?;
    validate_lifecycle_facts(binding, &program.read_set.core.facts)?;
    let expected = review_effects(binding)?;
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
    binding: &WorthQueryMandatoryReviewBinding,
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
        Err(program_mismatch("mandatory review operation contract"))
    }
}

fn validate_lifecycle_facts(
    binding: &WorthQueryMandatoryReviewBinding,
    facts: &(impl FactSequence + ?Sized),
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let approved = binding.mandatory().approved();
    let requested = approved.request_binding();
    if lifecycle_facts_are_exact(
        facts,
        WorthQueryElevationLifecycleFactExpectation::for_request(
            requested,
            LifecycleFactSelection {
                elevation: binding.elevation(),
                review: binding.review(),
                approver: WorthQueryExpectedLifecycleRelation::Present(approved.approver()),
                status: binding.terminal_status(),
                absent_fields: &[(binding.review(), binding.reviewed_at_field())],
                approver_relation: binding.approver_relation(),
                reviewer_relation: binding.reviewer_relation(),
            },
        ),
    ) {
        Ok(())
    } else {
        Err(program_mismatch("closed elevation review facts"))
    }
}

fn review_effects(
    binding: &WorthQueryMandatoryReviewBinding,
) -> Result<Vec<WorthQueryApplicationRealizedEffect>, WorthQueryApplicationAttemptDenial> {
    let key = canonical_key(
        binding
            .mandatory()
            .approved()
            .request_binding()
            .review_key()
            .to_owned(),
        "mandatory review",
    )?;
    Ok(vec![
        WorthQueryApplicationRealizedEffect::UpdateEntity {
            entity: binding.review_entity().to_owned(),
            entity_id: binding.review(),
            fields: BTreeMap::from([
                (
                    binding.review_status_field().clone(),
                    binding.completed_status().clone(),
                ),
                (
                    binding.reviewed_at_field().clone(),
                    binding.reviewed_at().clone(),
                ),
            ]),
        },
        WorthQueryApplicationRealizedEffect::CreateRelation {
            fields: Default::default(),
            kind: binding.reviewer_relation(),
            key,
            from: EntityReference::Existing(binding.reviewer()),
            to: EntityReference::Existing(binding.review()),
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
        WorthQueryApplicationAttemptDenialKind::MandatoryReviewProgramMismatch,
        subject,
    )
}
