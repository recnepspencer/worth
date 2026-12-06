mod authorization_path;
use super::authorization_policy::ApplicationAuthorizationPath;
use super::capability_identifier_validation::validate_capability_identifiers;
use super::declaration_denial::ApplicationSchemaDeclarationDenial;
use super::schema_member::ApplicationSchemaMember;
pub(super) use authorization_path::validate_authorization_path;

mod application_query;
mod field_path;
mod operation_targets;
mod principal_binding;
pub(super) use field_path::{validate_field_identifier, validate_field_locus};
use operation_targets::{
    validate_decision_read_target_identifiers, validate_program_target_identifiers,
};

pub(super) fn validate_schema_header(
    owner: &str,
    name: &str,
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    if !worth_foundational_identities::facade::is_valid_role_identifier(owner) {
        return Err(ApplicationSchemaDeclarationDenial::invalid_identifier(
            owner,
        ));
    }
    validate_simple_identifier(name)
}

pub(super) fn validate_simple_identifier(
    value: &str,
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    if !worth_foundational_identities::facade::is_valid_simple_identifier(value) {
        return Err(ApplicationSchemaDeclarationDenial::invalid_identifier(
            value,
        ));
    }
    Ok(())
}

pub(super) fn validate_member_identifiers(
    members: &[ApplicationSchemaMember],
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    for member in members {
        match member {
            ApplicationSchemaMember::DecisionReadScope { definition } => {
                for target in definition.targets() {
                    validate_decision_read_target_identifiers(target)?;
                }
                for relation in definition.derived_relations() {
                    validate_simple_identifier(relation)?;
                }
            }
            ApplicationSchemaMember::OperationDecisionReadScope { operation, scope } => {
                validate_simple_identifier(operation)?;
                validate_simple_identifier(scope)?;
            }
            ApplicationSchemaMember::ContentFormat { declaration } => {
                worth_foundational::facade::ContentFormat::new(
                    &declaration.name,
                    declaration.version,
                )
                .map_err(|_| ApplicationSchemaDeclarationDenial::InvalidContentFormat)?;
                if declaration.maximum_frame_bytes == 0 {
                    return Err(ApplicationSchemaDeclarationDenial::InvalidContentFormat);
                }
            }
            ApplicationSchemaMember::InvariantManagedIndexSource {
                invariant,
                requirement,
                ..
            } => {
                validate_simple_identifier(invariant)?;
                validate_simple_identifier(requirement.index())?;
            }
            ApplicationSchemaMember::ManagedIndex { definition } => {
                definition.validate().map_err(|cause| {
                    ApplicationSchemaDeclarationDenial::InvalidManagedIndex {
                        index: definition.parts().name.clone(),
                        cause,
                    }
                })?;
                validate_simple_identifier(&definition.parts().name)?;
                validate_simple_identifier(&definition.parts().entity)?;
            }
            ApplicationSchemaMember::ProjectedMemberDomain { definition } => {
                super::projected_member_domain::validate_member_identifiers(definition)?;
            }
            ApplicationSchemaMember::DerivedRelation { .. }
            | ApplicationSchemaMember::DerivedComponentSet { .. }
            | ApplicationSchemaMember::RuleReadableCollection { .. }
            | ApplicationSchemaMember::OperationDerivedRead { .. } => {
                super::derived_relation::validate_member_identifiers(member)?;
            }
            ApplicationSchemaMember::OperationBody { operation, body } => {
                validate_simple_identifier(operation)?;
                for step in body.scope_fields() {
                    validate_field_locus(
                        step.field().entity(),
                        step.field().aspect(),
                        step.field().field(),
                    )?;
                }
                if let Some(creation) = body.creation() {
                    validate_simple_identifier(creation.entity())?;
                    for step in creation.fields() {
                        validate_field_locus(
                            step.field().entity(),
                            step.field().aspect(),
                            step.field().field(),
                        )?;
                        if let Some(source) = step.source_field() {
                            validate_field_locus(source.entity(), source.aspect(), source.field())?;
                        }
                        if let Some(source) = step.related_source() {
                            for identifier in [&source.relation, &source.from, &source.to] {
                                validate_simple_identifier(identifier)?;
                            }
                        }
                    }
                }
            }
            ApplicationSchemaMember::ApplicationMutation { description } => {
                super::mutation_description_validation::validate_identifiers(description)?;
            }
            ApplicationSchemaMember::ApplicationInvariant {
                invariant,
                major,
                minor,
                required_groups,
                read_closure,
                applicability,
                provider,
                execution_point,
                enforcement,
                ..
            } => {
                validate_simple_identifier(invariant)?;
                validate_simple_identifier(provider)?;
                for target in read_closure.iter().chain(applicability) {
                    let value = match target {
                        super::ApplicationInvariantScopeTarget::Entity(value)
                        | super::ApplicationInvariantScopeTarget::Relation(value) => value,
                    };
                    validate_simple_identifier(value)?;
                }
                let valid_enforcement = matches!(
                    (execution_point, enforcement),
                    (
                        super::ApplicationInvariantExecutionPoint::CommitBoundary
                            | super::ApplicationInvariantExecutionPoint::MutationSensitive,
                        super::ApplicationInvariantEnforcement::BlockCommit
                    ) | (
                        super::ApplicationInvariantExecutionPoint::SnapshotPublication,
                        super::ApplicationInvariantEnforcement::BlockPublication
                    )
                );
                if (*major == 0 && *minor == 0)
                    || required_groups.is_empty()
                    || read_closure.is_empty()
                    || applicability.is_empty()
                    || !valid_enforcement
                {
                    return Err(
                        ApplicationSchemaDeclarationDenial::InvalidInvariantContract {
                            invariant: invariant.clone(),
                        },
                    );
                }
            }
            ApplicationSchemaMember::Entity { entity } => validate_simple_identifier(entity)?,
            ApplicationSchemaMember::Aspect { entity, aspect, .. } => {
                validate_identifiers([entity, aspect])?;
            }
            ApplicationSchemaMember::ScalarAspectField {
                entity,
                aspect,
                field,
            } => {
                validate_field_locus(entity, aspect, field)?;
            }
            ApplicationSchemaMember::Field {
                entity,
                aspect,
                field,
                unit,
                ..
            } => {
                validate_field_locus(entity, aspect, field)?;
                if let Some(unit) = unit {
                    validate_simple_identifier(unit)?;
                }
            }
            ApplicationSchemaMember::Relation {
                relation, from, to, ..
            } => {
                validate_identifiers([relation, from, to])?;
            }
            ApplicationSchemaMember::ComponentSet { definition } => {
                super::component_set::validate_identifiers(definition)?;
            }
            ApplicationSchemaMember::OperationComponentRead { definition } => {
                super::operation_component_read::validate_identifiers(definition)?;
            }
            ApplicationSchemaMember::PrincipalBinding {
                binding,
                global_source,
                mapping_entity,
                identity_aspect,
                identity_field,
                status_aspect,
                status_field,
                target_relation,
                principal_entity,
                principal_identity_aspect,
                principal_identity_field,
                ..
            } => principal_binding::validate(
                binding,
                global_source.as_deref(),
                mapping_entity,
                target_relation,
                principal_entity,
                [
                    (mapping_entity, identity_aspect, identity_field),
                    (mapping_entity, status_aspect, status_field),
                    (
                        principal_entity,
                        principal_identity_aspect,
                        principal_identity_field,
                    ),
                ],
            )?,
            ApplicationSchemaMember::ApplicationQuery { definition } => {
                application_query::validate(definition)?;
            }
            ApplicationSchemaMember::ApplicationResource { definition } => {
                definition
                    .validate()
                    .map_err(|_| ApplicationSchemaDeclarationDenial::InvalidApplicationResource)?;
            }
            ApplicationSchemaMember::ApplicationQueryInspection { .. }
            | ApplicationSchemaMember::ApplicationHistoryQuery { .. } => {
                application_query::validate_metadata(member)?;
            }
            ApplicationSchemaMember::RelationAspect { definition } => {
                definition.validate().map_err(|_| {
                    ApplicationSchemaDeclarationDenial::InvalidApplicationRelationAspect
                })?;
            }
            ApplicationSchemaMember::ApplicationCapability { contract } => {
                validate_capability_identifiers(contract)?;
            }
            ApplicationSchemaMember::ApplicationCapabilityContext {
                context,
                context_type,
            } => {
                validate_simple_identifier(context)?;
                validate_portable_type_identity(context_type)?;
            }
            ApplicationSchemaMember::ApplicationCapabilityContextEntitySlot {
                context,
                context_type,
                slot,
                slot_type,
                entity,
            } => {
                validate_identifiers([context, slot, entity])?;
                validate_portable_type_identity(context_type)?;
                validate_portable_type_identity(slot_type)?;
            }
            ApplicationSchemaMember::ApplicationCapabilityProvenance {
                provenance,
                provenance_type,
            } => {
                validate_simple_identifier(provenance)?;
                validate_portable_type_identity(provenance_type)?;
            }
            ApplicationSchemaMember::Operation {
                operation,
                input_type,
            } => {
                validate_simple_identifier(operation)?;
                validate_portable_type_identity(input_type)?;
            }
            ApplicationSchemaMember::OperationProgram { operation, target } => {
                validate_simple_identifier(operation)?;
                validate_program_target_identifiers(target)?;
            }
            ApplicationSchemaMember::OperationDecisionRead { operation, target } => {
                validate_simple_identifier(operation)?;
                validate_decision_read_target_identifiers(target)?;
            }
            ApplicationSchemaMember::OperationMutationPrecondition { operation, target } => {
                validate_simple_identifier(operation)?;
                validate_simple_identifier(target.entity())?;
                validate_simple_identifier(target.aspect())?;
                validate_field_identifier(target.field_name())?;
            }
            ApplicationSchemaMember::OperationProjectionWorkBudget { operation, .. } => {
                validate_simple_identifier(operation)?;
            }
            ApplicationSchemaMember::OperationExternalEffect {
                operation,
                effect,
                rust_payload_type,
                ..
            } => {
                validate_identifiers([operation, effect])?;
                validate_portable_type_identity(rust_payload_type)?;
            }
            ApplicationSchemaMember::OperationInboundOccurrence {
                operation,
                effect,
                source_identity,
                ..
            } => {
                validate_identifiers([operation, effect, source_identity])?;
            }
            ApplicationSchemaMember::OperationAftermath { operation, .. } => {
                validate_simple_identifier(operation)?;
            }
            ApplicationSchemaMember::Policy { policy } => validate_simple_identifier(policy)?,
            ApplicationSchemaMember::Ability {
                ability,
                scope_entity,
            } => validate_identifiers([ability, scope_entity])?,
            ApplicationSchemaMember::OperationPrincipalOnly { operation }
            | ApplicationSchemaMember::OperationReadingScopePath { operation, .. } => {
                validate_simple_identifier(operation)?;
            }
            ApplicationSchemaMember::OperationAbility {
                operation,
                ability,
                scope_entity,
            } => validate_identifiers([operation, ability, scope_entity])?,
            ApplicationSchemaMember::AbilityPolicy {
                ability,
                scope_entity,
                policy,
                paths,
            } => {
                validate_identifiers([ability, scope_entity, policy])?;
                for path in paths {
                    validate_authorization_path(path)?;
                }
            }
            ApplicationSchemaMember::AbilityMaterialization { ability, .. } => {
                validate_identifiers([ability])?
            }
            ApplicationSchemaMember::Unit { unit } => validate_simple_identifier(unit)?,
            ApplicationSchemaMember::Effect {
                effect,
                payload_type,
            } => {
                validate_simple_identifier(effect)?;
                validate_portable_type_identity(payload_type)?;
            }
            ApplicationSchemaMember::ApplicationNameScheme { definition } => {
                crate::application_naming::validate_erased_scheme_identifiers(definition)?;
            }
            ApplicationSchemaMember::ApplicationGroupNameScheme { definition } => {
                crate::application_naming::validate_erased_group_scheme_identifiers(definition)?;
            }
        }
    }
    Ok(())
}

fn validate_portable_type_identity(
    identity: &crate::portable_identity::WorthQueryPortableTypeIdentity,
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    identity
        .is_valid()
        .then_some(())
        .ok_or_else(|| ApplicationSchemaDeclarationDenial::invalid_identifier(identity.as_str()))
}

pub(super) fn validate_portable_type_identifier(
    value: &str,
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    if worth_foundational_identities::facade::is_valid_identifier_text(value) {
        Ok(())
    } else {
        Err(ApplicationSchemaDeclarationDenial::invalid_identifier(
            value,
        ))
    }
}

fn validate_identifiers<'a>(
    identifiers: impl IntoIterator<Item = &'a String>,
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    for identifier in identifiers {
        validate_simple_identifier(identifier)?;
    }
    Ok(())
}
