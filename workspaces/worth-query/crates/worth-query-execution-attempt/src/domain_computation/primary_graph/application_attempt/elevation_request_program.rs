use std::collections::BTreeMap;

use worth_relational::facade::identity::PartitionId;
use worth_relational::facade::symbols::ClientKey;
use worth_relational::facade::transactions::{CreatedEntityRef, EntityReference};

use super::effect_program::WorthQueryApplicationRealizedEffect;
use super::effect_validation::{canonical_key, denial};
use crate::domain_computation::application_contract_admission::application_contract_exactly_matches_program_targets;
use crate::domain_computation::authorization::WorthQueryElevationRequestBinding;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

use super::elevation_request_outcome::requested_outcome;
use super::governance_materialization::{GovernanceEffects, GovernanceReadSet};
use super::provider_execution::elevation_currentness::WorthQueryElevationCommitCurrentness;
use super::WorthQueryApplicationCommitOutcome;
use super::WorthQueryElevationRequestOutcome;
use crate::domain_computation::authorization::WorthQueryAdmittedApplicationOperation;

super::governance_kind_declaration::governance_kind! {
    /// Selects the elevation request lifecycle contract.
    ElevationRequest => WorthQueryElevationRequestProgram,
    binding: WorthQueryElevationRequestBinding => take_elevation_request_binding,
    target: Unit,
    required: ElevationTransitionRequired,
    mismatch: ElevationRequestProgramMismatch,
    direct_denial: DirectOnly,
    currentness: request,
    effects: expected_effects,
    outcome: WorthQueryElevationRequestOutcome => requested_outcome,
    materialize: materialize_elevation_request_program,
}

fn expected_effects<'binding, S, O, I, E>(
    binding: &'binding WorthQueryElevationRequestBinding,
    read_set: &GovernanceReadSet<S, O, I, E>,
    _target: (),
) -> Result<GovernanceEffects<'binding>, WorthQueryApplicationAttemptDenial> {
    let contracts = read_set.admission.allowed_graph_contract();
    validate_installed_program(binding, contracts)?;
    let effects = request_effects(binding)?;
    Ok(GovernanceEffects::new(
        effects,
        6 + usize::from(binding.resource_relation().is_some()),
        binding.lifecycle_effect(),
    ))
}

fn validate_installed_program(
    binding: &WorthQueryElevationRequestBinding,
    installed: &worth_query_installation::facade::WorthQueryCompiledApplicationOperationContracts,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    if application_contract_exactly_matches_program_targets(
        installed,
        binding.required_program_targets(),
    ) {
        Ok(())
    } else {
        Err(program_mismatch("elevation request operation program"))
    }
}

fn request_effects(
    binding: &WorthQueryElevationRequestBinding,
) -> Result<Vec<WorthQueryApplicationRealizedEffect>, WorthQueryApplicationAttemptDenial> {
    let elevation_key = canonical_key(binding.elevation_key().to_owned(), "elevation request")?;
    let review_key = canonical_key(binding.review_key().to_owned(), "mandatory review")?;
    let elevation = created(binding.elevation_kind(), &elevation_key);
    let review = created(binding.review_kind(), &review_key);
    let elevation_fields = elevation_fields(binding)?;
    let review_fields = review_fields(binding)?;
    let mut effects = vec![
        WorthQueryApplicationRealizedEffect::CreateEntity {
            kind: binding.elevation_kind(),
            key: elevation_key.clone(),
            fields: elevation_fields,
            secret_fields: None,
            partition: super::effect_program::WorthQueryApplicationCreationPartition::Issued,
        },
        WorthQueryApplicationRealizedEffect::CreateEntity {
            kind: binding.review_kind(),
            key: review_key.clone(),
            fields: review_fields,
            secret_fields: None,
            partition: super::effect_program::WorthQueryApplicationCreationPartition::Issued,
        },
        WorthQueryApplicationRealizedEffect::CreateRelation {
            fields: Default::default(),
            kind: binding.requester_relation(),
            key: elevation_key.clone(),
            from: EntityReference::Existing(binding.requester()),
            to: elevation.clone(),
        },
        WorthQueryApplicationRealizedEffect::CreateRelation {
            fields: Default::default(),
            kind: binding.grant_relation(),
            key: elevation_key.clone(),
            from: elevation.clone(),
            to: EntityReference::Existing(binding.grant()),
        },
        WorthQueryApplicationRealizedEffect::CreateRelation {
            fields: Default::default(),
            kind: binding.review_relation(),
            key: elevation_key.clone(),
            from: elevation.clone(),
            to: review.clone(),
        },
        WorthQueryApplicationRealizedEffect::CreateRelation {
            fields: Default::default(),
            kind: binding.review_scope_relation(),
            key: review_key,
            from: review,
            to: EntityReference::Existing(binding.resource()),
        },
    ];
    if let Some(resource_relation) = binding.resource_relation() {
        effects.push(WorthQueryApplicationRealizedEffect::CreateRelation {
            fields: Default::default(),
            kind: resource_relation,
            key: elevation_key,
            from: elevation,
            to: EntityReference::Existing(binding.resource()),
        });
    }
    Ok(effects)
}

fn elevation_fields(
    binding: &WorthQueryElevationRequestBinding,
) -> Result<
    BTreeMap<
        worth_foundational::facade::AspectFieldLocator,
        worth_foundational::facade::AspectValue,
    >,
    WorthQueryApplicationAttemptDenial,
> {
    exact_fields(
        [
            (
                binding.elevation_identity_field(),
                binding.elevation_identity(),
            ),
            (binding.reason_field(), binding.reason()),
            (binding.status_field(), binding.requested_status()),
            (binding.not_before_field(), binding.issued_at()),
            (binding.not_after_field(), binding.expires_at()),
        ],
        5,
        "elevation request fields",
    )
}

fn review_fields(
    binding: &WorthQueryElevationRequestBinding,
) -> Result<
    BTreeMap<
        worth_foundational::facade::AspectFieldLocator,
        worth_foundational::facade::AspectValue,
    >,
    WorthQueryApplicationAttemptDenial,
> {
    exact_fields(
        [
            (binding.review_identity_field(), binding.review_identity()),
            (binding.review_type_field(), binding.review_type()),
            (
                binding.review_status_field(),
                binding.review_required_status(),
            ),
        ],
        3,
        "mandatory review fields",
    )
}

fn exact_fields<'a, const N: usize>(
    fields: [(
        &'a worth_foundational::facade::AspectFieldLocator,
        &'a worth_foundational::facade::AspectValue,
    ); N],
    expected_len: usize,
    subject: &str,
) -> Result<
    BTreeMap<
        worth_foundational::facade::AspectFieldLocator,
        worth_foundational::facade::AspectValue,
    >,
    WorthQueryApplicationAttemptDenial,
> {
    let fields = fields
        .into_iter()
        .map(|(field, value)| (field.clone(), value.clone()))
        .collect::<BTreeMap<_, _>>();
    if fields.len() == expected_len {
        Ok(fields)
    } else {
        Err(program_mismatch(subject))
    }
}

fn created(kind_id: worth_relational::facade::identity::KindId, key: &str) -> EntityReference {
    EntityReference::Created(CreatedEntityRef {
        partition_id: PartitionId::main(),
        kind_id,
        client_key: ClientKey::raw(key.to_string()),
    })
}

fn program_mismatch(subject: impl Into<String>) -> WorthQueryApplicationAttemptDenial {
    denial(
        WorthQueryApplicationAttemptDenialKind::ElevationRequestProgramMismatch,
        subject,
    )
}
