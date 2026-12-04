use crate::domain_computation::primary_graph::application_attempt::fact::payload::FactSequence;
use std::collections::BTreeMap;

use super::effect_program::WorthQueryApplicationRealizedEffect;
use super::effect_validation::denial;
use super::elevation_lifecycle_facts::{
    lifecycle_facts_are_exact, LifecycleFactSelection, WorthQueryElevationLifecycleFactExpectation,
    WorthQueryExpectedLifecycleRelation,
};
use crate::domain_computation::authorization::WorthQueryElevationCloseBinding;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

use super::elevation_close_outcome::closed_outcome;
use super::governance_materialization::{GovernanceEffects, GovernanceReadSet};
use super::provider_execution::elevation_currentness::WorthQueryElevationCommitCurrentness;
use super::WorthQueryApplicationCommitOutcome;
use super::{WorthQueryApprovedElevation, WorthQueryElevationCloseOutcome};
use crate::domain_computation::authorization::WorthQueryAdmittedApplicationOperation;

super::governance_kind_declaration::governance_kind! {
    /// Selects the elevation close lifecycle contract.
    ElevationClose => WorthQueryElevationCloseProgram,
    binding: WorthQueryElevationCloseBinding => take_elevation_close_binding,
    target: Unit,
    required: ElevationTransitionRequired,
    mismatch: ElevationCloseProgramMismatch,
    direct_denial: CarriesPredecessor,
    currentness: close,
    effects: expected_effects,
    outcome: WorthQueryElevationCloseOutcome => closed_outcome,
    replay: elevation_close_binding => into_approved: WorthQueryApprovedElevation,
    materialize: materialize_elevation_close_program,
}

fn expected_effects<'binding, S, O, I, E>(
    binding: &'binding WorthQueryElevationCloseBinding,
    read_set: &GovernanceReadSet<S, O, I, E>,
    _target: (),
) -> Result<GovernanceEffects<'binding>, WorthQueryApplicationAttemptDenial> {
    super::elevation_lifecycle_contract::require_lifecycle_contract(
        read_set.admission.allowed_graph_contract(),
        binding.required_decision_reads(),
        binding.required_program_targets(),
        WorthQueryApplicationAttemptDenialKind::ElevationCloseProgramMismatch,
        "elevation close operation contract",
    )?;
    validate_lifecycle_facts(binding, &read_set.core.facts)?;
    let effects = close_effects(binding);
    Ok(GovernanceEffects::new(
        effects,
        1,
        binding.lifecycle_effect(),
    ))
}

fn validate_lifecycle_facts(
    binding: &WorthQueryElevationCloseBinding,
    facts: &(impl FactSequence + ?Sized),
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let requested = binding.approved().request_binding();
    if lifecycle_facts_are_exact(
        facts,
        WorthQueryElevationLifecycleFactExpectation::for_request(
            requested,
            LifecycleFactSelection {
                elevation: binding.elevation(),
                review: binding.review(),
                approver: WorthQueryExpectedLifecycleRelation::Present(
                    binding.approved().approver(),
                ),
                status: binding.approved_status(),
                absent_fields: &[(binding.elevation(), binding.closed_at_field())],
                approver_relation: binding.approver_relation(),
                reviewer_relation: binding.reviewer_relation(),
            },
        ),
    ) {
        Ok(())
    } else {
        Err(program_mismatch("approved elevation lifecycle facts"))
    }
}

fn close_effects(
    binding: &WorthQueryElevationCloseBinding,
) -> Vec<WorthQueryApplicationRealizedEffect> {
    vec![WorthQueryApplicationRealizedEffect::UpdateEntity {
        entity: binding.elevation_entity().to_owned(),
        entity_id: binding.elevation(),
        fields: BTreeMap::from([
            (
                binding.status_field().clone(),
                binding.closed_status().clone(),
            ),
            (
                binding.closed_at_field().clone(),
                binding.closed_at().clone(),
            ),
        ]),
    }]
}

fn program_mismatch(subject: impl Into<String>) -> WorthQueryApplicationAttemptDenial {
    denial(
        WorthQueryApplicationAttemptDenialKind::ElevationCloseProgramMismatch,
        subject,
    )
}
