use worth_query_declaration::facade::application_schema::ApplicationSchemaMember;

use crate::binary_encoding::BinaryEncodingSink;
use crate::binary_input::BinaryInput;
use crate::denial::{
    WorthQueryPackageArchiveDenial as Denial, WorthQueryPackageArchiveDenialKind as Kind,
};

use super::super::decode_budget::RecordDecodeAttempt;

mod application_naming;
mod authorization;
mod capability;
mod component_set;
mod coupled_outputs;
mod decision_read_scope;
mod derived_component_set;
mod derived_relation;
mod history;
mod inspection;
mod invariant;
mod invariant_source;
mod managed_index;
mod mutation_description;
mod operation;
mod projected_member_domain;
mod relation_aspect;
mod relation_graph;
mod resource;
mod resource_value;

mod schema;
mod source_disclosure;
mod vocabulary;

fn require_member_shape(member: &ApplicationSchemaMember) -> Result<(), Denial> {
    managed_index::require_shape(member)?;
    projected_member_domain::require_shape(member)?;
    inspection::require_shape(member)?;
    derived_relation::require_shape(member)?;
    if let ApplicationSchemaMember::DerivedComponentSet { definition } = member {
        derived_component_set::require_shape(definition)?;
    }
    if let ApplicationSchemaMember::RelationAspect { definition } = member {
        relation_aspect::require_shape(definition)?;
    }
    Ok(())
}

pub(super) fn require_encoding_contract(
    member: &ApplicationSchemaMember,
    maximum_depth: u32,
) -> Result<(), Denial> {
    require_member_shape(member)?;
    if let ApplicationSchemaMember::ApplicationResource { definition } = member {
        resource::require_encoding_contract(definition)?;
    }
    if matches!(
        member,
        ApplicationSchemaMember::OperationComponentRead { .. }
            | ApplicationSchemaMember::OperationReadingScopePath { .. }
    ) {
        super::super::operation_component_read::require_nesting_depth(maximum_depth)?;
    }
    if matches!(
        member,
        ApplicationSchemaMember::DecisionReadScope { .. }
            | ApplicationSchemaMember::ManagedIndex { .. }
            | ApplicationSchemaMember::InvariantManagedIndexSource { .. }
            | ApplicationSchemaMember::ApplicationInvariant { .. }
            | ApplicationSchemaMember::ProjectedMemberDomain { .. }
            | ApplicationSchemaMember::ApplicationQueryInspection { .. }
            | ApplicationSchemaMember::DerivedRelation { .. }
            | ApplicationSchemaMember::ComponentSet { .. }
            | ApplicationSchemaMember::DerivedComponentSet { .. }
            | ApplicationSchemaMember::ApplicationMutation { .. }
            | ApplicationSchemaMember::OperationBody { .. }
            | ApplicationSchemaMember::ApplicationNameScheme { .. }
            | ApplicationSchemaMember::ApplicationGroupNameScheme { .. }
            | ApplicationSchemaMember::Relation { integrity: worth_query_declaration::facade::application_schema::ApplicationRelationIntegrityRecord { reaches_at_least: Some(_), .. }, .. }
    ) && maximum_depth < 2
    {
        return Err(Denial::new(Kind::NestingDepthBudgetExceeded));
    }
    if matches!(member, ApplicationSchemaMember::OperationAftermath { contract, .. }
        if contract.correction_binding().is_some())
        && maximum_depth < 2
    {
        return Err(Denial::new(Kind::NestingDepthBudgetExceeded));
    }
    if let ApplicationSchemaMember::OperationBody { body, .. } = member {
        crate::record::operation_body::require_nesting_depth(body, maximum_depth)?;
    }
    capability::require_nesting_depth(member, maximum_depth)
}

pub(super) fn write(
    output: &mut dyn BinaryEncodingSink,
    member: &ApplicationSchemaMember,
) -> Result<(), Denial> {
    require_member_shape(member)?;
    if let ApplicationSchemaMember::ApplicationResource { definition } = member {
        resource::require_encoding_contract(definition)?;
    }
    output.u16(member_tag(member))?;
    match member {
        ApplicationSchemaMember::DecisionReadScope { .. }
        | ApplicationSchemaMember::OperationDecisionReadScope { .. } => {
            decision_read_scope::write(output, member)
        }
        ApplicationSchemaMember::InvariantManagedIndexSource { .. } => {
            invariant_source::write(output, member)
        }
        ApplicationSchemaMember::ManagedIndex { definition } => {
            managed_index::write(output, definition)
        }
        ApplicationSchemaMember::DerivedComponentSet { definition } => {
            derived_component_set::write(output, definition)
        }
        ApplicationSchemaMember::ProjectedMemberDomain { definition } => {
            projected_member_domain::write(output, definition)
        }
        ApplicationSchemaMember::DerivedRelation { .. }
        | ApplicationSchemaMember::RuleReadableCollection { .. }
        | ApplicationSchemaMember::OperationDerivedRead { .. } => {
            derived_relation::write(output, member)
        }
        ApplicationSchemaMember::OperationComponentRead { definition } => {
            super::super::operation_component_read::write(output, definition)
        }
        ApplicationSchemaMember::OperationReadingScopePath { operation, path } => {
            output.text(operation)?;
            super::super::application_query::write_root_path(output, path)
        }
        ApplicationSchemaMember::ComponentSet { definition } => {
            component_set::write(output, definition)
        }
        ApplicationSchemaMember::ApplicationResource { definition } => {
            resource::write(output, definition)
        }
        ApplicationSchemaMember::ApplicationMutation { description } => {
            mutation_description::write(output, description)
        }
        ApplicationSchemaMember::ApplicationHistoryQuery { definition } => {
            history::write(output, definition)
        }
        ApplicationSchemaMember::ApplicationQueryInspection { definition } => {
            inspection::write(output, definition)
        }
        ApplicationSchemaMember::RelationAspect { definition } => {
            relation_aspect::write(output, definition)
        }
        ApplicationSchemaMember::OperationBody { operation, body } => {
            output.text(operation)?;
            super::super::operation_body::write(output, body)
        }
        ApplicationSchemaMember::ApplicationInvariant { .. } => invariant::write(output, member),
        ApplicationSchemaMember::ScalarAspectField {
            entity,
            aspect,
            field,
        } => {
            output.text(entity)?;
            output.text(aspect)?;
            output.text(field)
        }
        ApplicationSchemaMember::ContentFormat { .. }
        | ApplicationSchemaMember::Entity { .. }
        | ApplicationSchemaMember::Aspect { .. }
        | ApplicationSchemaMember::Field { .. }
        | ApplicationSchemaMember::Relation { .. }
        | ApplicationSchemaMember::PrincipalBinding { .. } => schema::write(output, member),
        ApplicationSchemaMember::ApplicationQuery { .. }
        | ApplicationSchemaMember::ApplicationCapability { .. }
        | ApplicationSchemaMember::ApplicationCapabilityContext { .. }
        | ApplicationSchemaMember::ApplicationCapabilityContextEntitySlot { .. }
        | ApplicationSchemaMember::ApplicationCapabilityProvenance { .. } => {
            capability::write(output, member)
        }
        ApplicationSchemaMember::Operation { .. }
        | ApplicationSchemaMember::OperationProgram { .. }
        | ApplicationSchemaMember::OperationDecisionRead { .. }
        | ApplicationSchemaMember::OperationMutationPrecondition { .. }
        | ApplicationSchemaMember::OperationProjectionWorkBudget { .. }
        | ApplicationSchemaMember::OperationExternalEffect { .. }
        | ApplicationSchemaMember::OperationInboundOccurrence { .. }
        | ApplicationSchemaMember::OperationAftermath { .. } => operation::write(output, member),
        ApplicationSchemaMember::Policy { .. }
        | ApplicationSchemaMember::Ability { .. }
        | ApplicationSchemaMember::OperationPrincipalOnly { .. }
        | ApplicationSchemaMember::OperationAbility { .. }
        | ApplicationSchemaMember::AbilityPolicy { .. }
        | ApplicationSchemaMember::AbilityMaterialization { .. } => {
            authorization::write(output, member)
        }
        ApplicationSchemaMember::Unit { .. } | ApplicationSchemaMember::Effect { .. } => {
            vocabulary::write(output, member)
        }
        ApplicationSchemaMember::ApplicationNameScheme { definition } => {
            application_naming::write(output, definition)
        }
        ApplicationSchemaMember::ApplicationGroupNameScheme { definition } => {
            application_naming::write_group(output, definition)
        }
    }
}

pub(super) fn decode(
    input: &mut BinaryInput<'_>,
    budget: &mut RecordDecodeAttempt,
) -> Result<ApplicationSchemaMember, Denial> {
    match input.u16()? {
        68 => Ok(ApplicationSchemaMember::OperationReadingScopePath {
            operation: input.text()?.to_owned(),
            path: super::super::application_query::decode_root_path(input, budget)?,
        }),
        58 => application_naming::decode_group(input, budget),
        57 => application_naming::decode(input, budget),
        tag @ 55..=56 => decision_read_scope::decode(tag, input, budget),
        invariant_source::DISPATCH_TAG => invariant_source::decode(input, budget, true),
        invariant_source::READ_TAG => invariant_source::decode(input, budget, false),
        50 => Ok(ApplicationSchemaMember::ScalarAspectField {
            entity: input.text()?.to_owned(),
            aspect: input.text()?.to_owned(),
            field: input.text()?.to_owned(),
        }),
        48 => managed_index::decode(input, budget),
        46 => derived_component_set::decode(input, budget),
        47 => derived_relation::decode(47, input, budget),
        45 => inspection::decode(input, budget),
        44 => projected_member_domain::decode(input, budget),
        tag @ 42..=43 => derived_relation::decode(tag, input, budget),
        tag @ (resource::FIXED_DELAY_TAG | resource::POLICY_BUNDLE_TAG) => {
            resource::decode(tag, input, budget)
                .map(|definition| ApplicationSchemaMember::ApplicationResource { definition })
        }

        36 => history::decode(input, budget)
            .map(|definition| ApplicationSchemaMember::ApplicationHistoryQuery { definition }),
        tag @ (relation_aspect::LEGACY_TAG
        | relation_aspect::INDEXED_TAG
        | relation_aspect::CANONICAL_TAG) => relation_aspect::decode(tag, input, budget)
            .map(|definition| ApplicationSchemaMember::RelationAspect { definition }),
        40 => Ok(ApplicationSchemaMember::OperationComponentRead {
            definition: super::super::operation_component_read::decode(input, budget)?,
        }),
        38 => component_set::decode(input, budget),
        tag @ (1..=5
        | 25..=26
        | 52..=54
        | schema::CANONICAL_FIELD_TAG
        | schema::GLOBAL_SUBJECT_BINDING_TAG) => schema::decode(tag, input, budget),
        tag @ (6..=10 | 33 | 59) => capability::decode(tag, input, budget),
        tag @ 11..=14
        | tag @ 16..=18
        | tag @ (29 | 30 | 35 | operation::INBOUND_WITH_COMPLETION_TAG) => {
            operation::decode(tag, input, budget)
        }
        tag
        @ (19..=22 | authorization::PRINCIPAL_ONLY_TAG | authorization::MATERIALIZATION_TAG) => {
            authorization::decode(tag, input, budget)
        }
        tag @ 23..=24 => vocabulary::decode(tag, input),
        tag @ (27 | 34) => invariant::decode(tag, input, budget),
        31 => mutation_description::decode(input, budget),
        32 => Ok(ApplicationSchemaMember::OperationBody {
            operation: input.text()?.to_owned(),
            body: super::super::operation_body::decode(input, budget)?,
        }),
        _ => Err(Denial::new(Kind::UnsupportedRecordVariant)),
    }
}

pub(super) fn member_tag(member: &ApplicationSchemaMember) -> u16 {
    match member {
        ApplicationSchemaMember::DecisionReadScope { .. } => 55,
        ApplicationSchemaMember::OperationDecisionReadScope { .. } => 56,
        ApplicationSchemaMember::ContentFormat { .. } => 52,
        ApplicationSchemaMember::Field { .. } => schema::field_tag(member),
        ApplicationSchemaMember::InvariantManagedIndexSource { requirement, .. } => {
            if requirement.dispatches() {
                invariant_source::DISPATCH_TAG
            } else {
                invariant_source::READ_TAG
            }
        }
        ApplicationSchemaMember::ScalarAspectField { .. } => 50,
        ApplicationSchemaMember::ManagedIndex { .. } => 48,
        ApplicationSchemaMember::ProjectedMemberDomain { .. } => 44,
        ApplicationSchemaMember::ApplicationQueryInspection { .. } => 45,
        ApplicationSchemaMember::DerivedRelation { .. } => 47,
        ApplicationSchemaMember::DerivedComponentSet { .. } => 46,
        ApplicationSchemaMember::RuleReadableCollection { .. } => 42,
        ApplicationSchemaMember::OperationDerivedRead { .. } => 43,
        ApplicationSchemaMember::ApplicationResource { definition } => resource::tag(definition),

        ApplicationSchemaMember::ApplicationHistoryQuery { .. } => 36,
        ApplicationSchemaMember::RelationAspect { definition } => relation_aspect::tag(definition),
        ApplicationSchemaMember::OperationComponentRead { .. } => 40,
        ApplicationSchemaMember::OperationReadingScopePath { .. } => 68,
        ApplicationSchemaMember::ComponentSet { .. } => 38,
        ApplicationSchemaMember::ApplicationMutation { .. } => 31,
        ApplicationSchemaMember::ApplicationInvariant { maximum_work_units: None, .. } => 34,
        ApplicationSchemaMember::ApplicationInvariant { .. } => 27,
        ApplicationSchemaMember::Entity { .. } => 1,
        ApplicationSchemaMember::Aspect { .. } => 2,
        ApplicationSchemaMember::Relation { integrity, .. }
            if *integrity
                != worth_query_declaration::facade::application_schema::ApplicationRelationIntegrity::same_context_unbounded_retain_dangling().into() =>
        {
            26
        }
        ApplicationSchemaMember::Relation { .. } => 4,
        ApplicationSchemaMember::PrincipalBinding { global_source: Some(_), .. } => schema::GLOBAL_SUBJECT_BINDING_TAG,
        ApplicationSchemaMember::PrincipalBinding { global_source: None, .. } => 5,
        ApplicationSchemaMember::ApplicationQuery { .. } => 6,
        ApplicationSchemaMember::ApplicationCapability { contract } => {
            capability::capability_member_tag(contract)
        }
        ApplicationSchemaMember::ApplicationCapabilityContext { .. } => 8,
        ApplicationSchemaMember::ApplicationCapabilityContextEntitySlot { .. } => 9,
        ApplicationSchemaMember::ApplicationCapabilityProvenance { .. } => 10,
        ApplicationSchemaMember::Operation { .. } => 11,
        ApplicationSchemaMember::OperationProgram { .. } => 12,
        ApplicationSchemaMember::OperationDecisionRead { .. } => 13,
        ApplicationSchemaMember::OperationMutationPrecondition { .. } => 14,
        ApplicationSchemaMember::OperationProjectionWorkBudget { .. } => 16,
        ApplicationSchemaMember::OperationExternalEffect { .. } => 17,
        ApplicationSchemaMember::OperationInboundOccurrence { completion_operation: Some(_), .. } => operation::INBOUND_WITH_COMPLETION_TAG,
        ApplicationSchemaMember::OperationInboundOccurrence { .. } => 30,
        ApplicationSchemaMember::OperationAftermath { contract, .. }
            if contract.correction_binding().is_some() => 35,
        ApplicationSchemaMember::OperationAftermath { .. } => 18,
        ApplicationSchemaMember::OperationBody { .. } => 32,
        ApplicationSchemaMember::Policy { .. } => 19,
        ApplicationSchemaMember::Ability { .. } => 20,
        ApplicationSchemaMember::OperationPrincipalOnly { .. } => authorization::PRINCIPAL_ONLY_TAG,
        ApplicationSchemaMember::OperationAbility { .. } => 21,
        ApplicationSchemaMember::AbilityPolicy { .. } => 22,
        ApplicationSchemaMember::AbilityMaterialization { .. } => authorization::MATERIALIZATION_TAG,
        ApplicationSchemaMember::Unit { .. } => 23,
        ApplicationSchemaMember::Effect { .. } => 24,
        ApplicationSchemaMember::ApplicationNameScheme { .. } => 57,
        ApplicationSchemaMember::ApplicationGroupNameScheme { .. } => 58,
    }
}
