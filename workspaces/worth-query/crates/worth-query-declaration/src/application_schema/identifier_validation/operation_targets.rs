//! Identifier validation for declared operation decision and program targets.
use super::{
    validate_field_identifier, validate_field_locus, validate_identifiers,
    validate_simple_identifier, ApplicationSchemaDeclarationDenial,
};
use crate::application_schema::schema_member::{
    ApplicationOperationDecisionReadTarget, ApplicationOperationProgramTarget,
};

pub(super) fn validate_decision_read_target_identifiers(
    target: &ApplicationOperationDecisionReadTarget,
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    match target {
        ApplicationOperationDecisionReadTarget::ManagedIndex { parent } => {
            let p = parent.parts();
            validate_identifiers([
                &p.query_name,
                &p.scope_entity,
                &p.scope_aspect,
                &p.principal_binding,
            ])?;
            validate_field_identifier(&p.scope_field)
        }
        ApplicationOperationDecisionReadTarget::SharedOwnerManagedIndex {
            parent,
            relation,
            owner,
            member,
        } => {
            validate_decision_read_target_identifiers(
                &ApplicationOperationDecisionReadTarget::ManagedIndex {
                    parent: parent.clone(),
                },
            )?;
            validate_identifiers([relation, owner, member])
        }
        ApplicationOperationDecisionReadTarget::Entity { entity } => {
            validate_simple_identifier(entity)
        }
        ApplicationOperationDecisionReadTarget::Field {
            entity,
            aspect,
            field,
        } => validate_field_locus(entity, aspect, field),
        ApplicationOperationDecisionReadTarget::Relation { relation, from, to } => {
            validate_identifiers([relation, from, to])
        }
        ApplicationOperationDecisionReadTarget::RelationField {
            relation,
            from,
            to,
            aspect,
            field,
        } => {
            validate_identifiers([from, to])?;
            validate_field_locus(relation, aspect, field)
        }
    }
}

pub(super) fn validate_program_target_identifiers(
    target: &ApplicationOperationProgramTarget,
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    match target {
        ApplicationOperationProgramTarget::RemoveAspect { entity, aspect } => {
            validate_identifiers([entity, aspect])
        }
        ApplicationOperationProgramTarget::Create { entity }
        | ApplicationOperationProgramTarget::Delete { entity } => {
            validate_simple_identifier(entity)
        }
        ApplicationOperationProgramTarget::InitializeField {
            entity,
            aspect,
            field,
        }
        | ApplicationOperationProgramTarget::Write {
            entity,
            aspect,
            field,
        } => validate_field_locus(entity, aspect, field),
        ApplicationOperationProgramTarget::Link { relation, from, to }
        | ApplicationOperationProgramTarget::Unlink { relation, from, to } => {
            validate_identifiers([relation, from, to])
        }
        ApplicationOperationProgramTarget::Emit { effect } => validate_simple_identifier(effect),
        ApplicationOperationProgramTarget::InitializeRelationField {
            relation,
            from,
            to,
            aspect,
            field,
        }
        | ApplicationOperationProgramTarget::WriteRelationField {
            relation,
            from,
            to,
            aspect,
            field,
        } => {
            validate_identifiers([relation, from, to, aspect])?;
            validate_field_identifier(field)
        }
    }
}
