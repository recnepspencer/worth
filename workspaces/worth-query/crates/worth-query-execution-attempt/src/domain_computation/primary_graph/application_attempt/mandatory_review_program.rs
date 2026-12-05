use crate::domain_computation::primary_graph::application_attempt::fact::payload::FactSequence;
use std::collections::BTreeMap;

use worth_relational::facade::transactions::EntityReference;

use super::effect_program::WorthQueryApplicationRealizedEffect;
use super::effect_validation::{canonical_key, denial};
use super::elevation_lifecycle_facts::{
    lifecycle_facts_are_exact, LifecycleFactSelection, WorthQueryElevationLifecycleFactExpectation,
    WorthQueryExpectedLifecycleRelation,
};
use crate::domain_computation::authorization::WorthQueryMandatoryReviewBinding;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

use super::governance_materialization::{GovernanceEffects, GovernanceReadSet};
use super::mandatory_review_outcome::reviewed_outcome;
use super::provider_execution::elevation_currentness::WorthQueryElevationCommitCurrentness;
use super::WorthQueryApplicationCommitOutcome;
use super::{WorthQueryMandatoryReview, WorthQueryMandatoryReviewOutcome};
use crate::domain_computation::authorization::WorthQueryAdmittedApplicationOperation;

super::governance_kind_declaration::governance_kind! {
    /// Selects the mandatory review lifecycle contract.
    MandatoryReview => WorthQueryMandatoryReviewProgram,
    binding: WorthQueryMandatoryReviewBinding => take_mandatory_review_binding,
    target: Unit,
    required: ElevationTransitionRequired,
    mismatch: MandatoryReviewProgramMismatch,
    direct_denial: CarriesPredecessor,
    currentness: None,
    effects: expected_effects,
    outcome: WorthQueryMandatoryReviewOutcome => reviewed_outcome,
    replay: mandatory_review_binding => into_mandatory: WorthQueryMandatoryReview,
    materialize: materialize_mandatory_review_program,
}

fn expected_effects<'binding, S, O, I, E>(
    binding: &'binding WorthQueryMandatoryReviewBinding,
    read_set: &GovernanceReadSet<S, O, I, E>,
    _target: (),
) -> Result<GovernanceEffects<'binding>, WorthQueryApplicationAttemptDenial> {
    super::elevation_lifecycle_contract::require_lifecycle_contract(
        read_set.admission.allowed_graph_contract(),
        binding.required_decision_reads(),
        binding.required_program_targets(),
        WorthQueryApplicationAttemptDenialKind::MandatoryReviewProgramMismatch,
        "mandatory review operation contract",
    )?;
    validate_lifecycle_facts(binding, &read_set.core.facts)?;
    let effects = review_effects(binding)?;
    Ok(GovernanceEffects::new(
        effects,
        2,
        binding.lifecycle_effect(),
    ))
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

fn program_mismatch(subject: impl Into<String>) -> WorthQueryApplicationAttemptDenial {
    denial(
        WorthQueryApplicationAttemptDenialKind::MandatoryReviewProgramMismatch,
        subject,
    )
}
