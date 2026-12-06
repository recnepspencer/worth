mod coupled_outputs;
mod decision_read_scope;
use crate::application_schema::canonical_basis::ApplicationSchemaCanonicalBasis;
use crate::application_schema::ApplicationSchemaMember;

mod aftermath;
mod application_naming;
mod authorization;
mod capability;
mod derived_relation;
mod field;
mod invariant;
mod invariant_source;
mod managed_index;
mod mutation_description;
mod operation;
mod principal_binding;
mod projected_member_domain;
mod relation_aspect;
mod relation_graph;
mod resource;

pub(super) use relation_aspect::append_relation_field;
mod schema;
mod vocabulary;

pub(super) fn append_member(
    basis: &mut ApplicationSchemaCanonicalBasis,
    index: usize,
    member: &ApplicationSchemaMember,
) {
    let prefix = format!("member[{index}]");
    match member {
        ApplicationSchemaMember::DecisionReadScope { .. }
        | ApplicationSchemaMember::OperationDecisionReadScope { .. } => {
            decision_read_scope::append(basis, &prefix, member)
        }
        ApplicationSchemaMember::ContentFormat { declaration } => {
            basis.text(format!("{prefix}.kind"), "content-format");
            basis.text(
                format!("{prefix}.identity"),
                &worth_foundational_identities::facade::CanonicalDigestId::new(
                    declaration.identity,
                )
                .render_hex(),
            );
            basis.text(format!("{prefix}.name"), &declaration.name);
            basis.u32(format!("{prefix}.version"), declaration.version);
            basis.u64(
                format!("{prefix}.maximum-frame-bytes"),
                declaration.maximum_frame_bytes,
            );
        }
        ApplicationSchemaMember::InvariantManagedIndexSource { .. } => {
            invariant_source::append(basis, &prefix, member)
        }
        ApplicationSchemaMember::ManagedIndex { definition } => {
            managed_index::append(basis, &prefix, definition)
        }
        ApplicationSchemaMember::ProjectedMemberDomain { definition } => {
            projected_member_domain::append(basis, &prefix, definition)
        }
        ApplicationSchemaMember::DerivedRelation { .. }
        | ApplicationSchemaMember::DerivedComponentSet { .. }
        | ApplicationSchemaMember::RuleReadableCollection { .. }
        | ApplicationSchemaMember::OperationDerivedRead { .. } => {
            derived_relation::append(basis, &prefix, member)
        }
        ApplicationSchemaMember::ApplicationResource { definition } => {
            resource::append(basis, &prefix, definition)
        }
        ApplicationSchemaMember::RelationAspect { definition } => {
            relation_aspect::append(basis, &prefix, definition)
        }
        ApplicationSchemaMember::ApplicationMutation { description } => {
            mutation_description::append(basis, &prefix, description)
        }
        ApplicationSchemaMember::ApplicationInvariant { .. } => {
            invariant::append(basis, &prefix, member)
        }
        ApplicationSchemaMember::ScalarAspectField {
            entity,
            aspect,
            field,
        } => {
            basis.text(format!("{prefix}.kind"), "scalar-aspect-field");
            basis.text(format!("{prefix}.entity"), entity);
            basis.text(format!("{prefix}.aspect"), aspect);
            basis.text(format!("{prefix}.field"), field);
        }
        ApplicationSchemaMember::Entity { .. }
        | ApplicationSchemaMember::Aspect { .. }
        | ApplicationSchemaMember::Field { .. }
        | ApplicationSchemaMember::Relation { .. }
        | ApplicationSchemaMember::ComponentSet { .. }
        | ApplicationSchemaMember::PrincipalBinding { .. } => {
            schema::append_schema_member(basis, &prefix, member)
        }
        ApplicationSchemaMember::ApplicationQuery { .. } => {}
        ApplicationSchemaMember::ApplicationHistoryQuery { .. }
        | ApplicationSchemaMember::ApplicationQueryInspection { .. }
        | ApplicationSchemaMember::ApplicationCapability { .. }
        | ApplicationSchemaMember::ApplicationCapabilityContext { .. }
        | ApplicationSchemaMember::ApplicationCapabilityContextEntitySlot { .. }
        | ApplicationSchemaMember::ApplicationCapabilityProvenance { .. } => {
            capability::append_capability_member(basis, &prefix, member)
        }
        ApplicationSchemaMember::Operation { .. }
        | ApplicationSchemaMember::OperationComponentRead { .. }
        | ApplicationSchemaMember::OperationProgram { .. }
        | ApplicationSchemaMember::OperationDecisionRead { .. }
        | ApplicationSchemaMember::OperationMutationPrecondition { .. }
        | ApplicationSchemaMember::OperationProjectionWorkBudget { .. }
        | ApplicationSchemaMember::OperationExternalEffect { .. }
        | ApplicationSchemaMember::OperationInboundOccurrence { .. }
        | ApplicationSchemaMember::OperationAftermath { .. } => {
            operation::append_operation_member(basis, &prefix, member)
        }
        ApplicationSchemaMember::OperationBody { operation, body } => {
            operation::append_body(basis, &prefix, operation, body);
        }
        ApplicationSchemaMember::Policy { .. }
        | ApplicationSchemaMember::Ability { .. }
        | ApplicationSchemaMember::OperationPrincipalOnly { .. }
        | ApplicationSchemaMember::OperationReadingScopePath { .. }
        | ApplicationSchemaMember::OperationAbility { .. }
        | ApplicationSchemaMember::AbilityPolicy { .. }
        | ApplicationSchemaMember::AbilityMaterialization { .. } => {
            authorization::append_authorization_member(basis, &prefix, member)
        }
        ApplicationSchemaMember::Unit { .. } | ApplicationSchemaMember::Effect { .. } => {
            vocabulary::append_vocabulary_member(basis, &prefix, member)
        }
        ApplicationSchemaMember::ApplicationNameScheme { definition } => {
            application_naming::append(basis, &prefix, definition)
        }
        ApplicationSchemaMember::ApplicationGroupNameScheme { definition } => {
            application_naming::append_group(basis, &prefix, definition)
        }
    }
}
