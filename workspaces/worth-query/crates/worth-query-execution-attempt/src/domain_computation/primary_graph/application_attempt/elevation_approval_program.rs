use crate::domain_computation::primary_graph::application_attempt::fact::payload::FactSequence;
use std::collections::BTreeMap;

use worth_relational::facade::transactions::EntityReference;

use super::effect_program::WorthQueryApplicationRealizedEffect;
use super::effect_validation::{canonical_key, denial};
use super::elevation_lifecycle_facts::{
    lifecycle_facts_are_exact, LifecycleFactSelection, WorthQueryElevationLifecycleFactExpectation,
    WorthQueryExpectedLifecycleRelation,
};
use crate::domain_computation::authorization::WorthQueryElevationApprovalBinding;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

use super::elevation_approval_outcome::approved_outcome;
use super::governance_materialization::{GovernanceEffects, GovernanceReadSet};
use super::provider_execution::elevation_currentness::WorthQueryElevationCommitCurrentness;
use super::WorthQueryApplicationCommitOutcome;
use super::{WorthQueryElevationApprovalOutcome, WorthQueryRequestedElevation};
use crate::domain_computation::authorization::WorthQueryAdmittedApplicationOperation;

super::governance_kind_declaration::governance_kind! {
    /// Selects the elevation approval lifecycle contract.
    ElevationApproval => WorthQueryElevationApprovalProgram,
    binding: WorthQueryElevationApprovalBinding => take_elevation_approval_binding,
    target: Unit,
    required: ElevationTransitionRequired,
    mismatch: ElevationApprovalProgramMismatch,
    direct_denial: CarriesPredecessor,
    currentness: approval,
    effects: expected_effects,
    outcome: WorthQueryElevationApprovalOutcome => approved_outcome,
    replay: elevation_approval_binding => into_requested: WorthQueryRequestedElevation,
    materialize: materialize_elevation_approval_program,
}

fn expected_effects<'binding, S, O, I, E>(
    binding: &'binding WorthQueryElevationApprovalBinding,
    read_set: &GovernanceReadSet<S, O, I, E>,
    _target: (),
) -> Result<GovernanceEffects<'binding>, WorthQueryApplicationAttemptDenial> {
    super::elevation_lifecycle_contract::require_lifecycle_contract(
        read_set.admission.allowed_graph_contract(),
        binding.required_decision_reads(),
        binding.required_program_targets(),
        WorthQueryApplicationAttemptDenialKind::ElevationApprovalProgramMismatch,
        "elevation approval operation contract",
    )?;
    validate_lifecycle_facts(binding, &read_set.core.facts)?;
    let effects = approval_effects(binding)?;
    Ok(GovernanceEffects::new(
        effects,
        2,
        binding.lifecycle_effect(),
    ))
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

fn program_mismatch(subject: impl Into<String>) -> WorthQueryApplicationAttemptDenial {
    denial(
        WorthQueryApplicationAttemptDenialKind::ElevationApprovalProgramMismatch,
        subject,
    )
}
