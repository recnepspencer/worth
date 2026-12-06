//! Operation footprints: what each operation reads, writes, links, emits and
//! requires, read straight from its declaration members.

use std::collections::BTreeMap;

use worth_query_declaration::facade::application_schema::{
    ApplicationOperationDecisionReadTarget as ReadTarget,
    ApplicationOperationProgramTarget as ProgramTarget, ApplicationSchemaMember as Member,
};

use super::super::catalog::OperationContractSummary;

pub(super) fn operations(members: &[Member]) -> Vec<OperationContractSummary> {
    let mut operations = BTreeMap::<&str, OperationContractSummary>::new();
    for member in members {
        record_operation_member(&mut operations, member);
    }
    operations
        .into_values()
        .map(|mut operation| {
            for names in [
                &mut operation.read_entities,
                &mut operation.read_fields,
                &mut operation.read_relations,
                &mut operation.write_fields,
                &mut operation.creates_entities,
                &mut operation.deletes_entities,
                &mut operation.links_relations,
                &mut operation.unlinks_relations,
                &mut operation.emits_effects,
            ] {
                names.sort();
                names.dedup();
            }
            operation.required_abilities.sort();
            operation.required_abilities.dedup();
            operation
        })
        .collect()
}

fn operation<'m, 'o>(
    operations: &'o mut BTreeMap<&'m str, OperationContractSummary>,
    name: &'m str,
) -> &'o mut OperationContractSummary {
    operations
        .entry(name)
        .or_insert_with(|| OperationContractSummary {
            identity: name.to_owned(),
            ..OperationContractSummary::default()
        })
}

fn record_operation_member<'m>(
    operations: &mut BTreeMap<&'m str, OperationContractSummary>,
    member: &'m Member,
) {
    match member {
        Member::Operation {
            operation: name, ..
        } => {
            operation(operations, name);
        }
        Member::OperationDecisionRead {
            operation: name,
            target,
        } => record_decision_read(operation(operations, name), target),
        Member::OperationProgram {
            operation: name,
            target,
        } => record_program_target(operation(operations, name), target),
        Member::OperationAbility {
            operation: name,
            ability,
            scope_entity,
        } => {
            let pair = (ability.clone(), scope_entity.clone());
            operation(operations, name).required_abilities.push(pair);
        }
        Member::OperationPrincipalOnly { operation: name } => {
            operation(operations, name).principal_only = true;
        }
        Member::OperationExternalEffect {
            operation: name,
            correlation_family: family,
            ..
        } => operation(operations, name).external_effect_family = Some(family.as_str().to_owned()),
        Member::OperationAftermath {
            operation: name, ..
        } => {
            operation(operations, name).has_aftermath = true;
        }
        _ => {}
    }
}

fn record_decision_read(summary: &mut OperationContractSummary, target: &ReadTarget) {
    match target {
        ReadTarget::Entity { entity } => summary.read_entities.push(entity.clone()),
        ReadTarget::Field {
            entity,
            aspect,
            field,
        }
        | ReadTarget::RelationField {
            relation: entity,
            aspect,
            field,
            ..
        } => {
            summary
                .read_fields
                .push(format!("{entity}.{aspect}.{field}"));
        }
        ReadTarget::Relation { relation, .. } => summary.read_relations.push(relation.clone()),
        ReadTarget::ManagedIndex { .. } | ReadTarget::SharedOwnerManagedIndex { .. } => {}
    }
}

fn record_program_target(summary: &mut OperationContractSummary, target: &ProgramTarget) {
    match target {
        ProgramTarget::Create { entity } => summary.creates_entities.push(entity.clone()),
        ProgramTarget::Delete { entity } => summary.deletes_entities.push(entity.clone()),
        ProgramTarget::InitializeField {
            entity,
            aspect,
            field,
        }
        | ProgramTarget::Write {
            entity,
            aspect,
            field,
        }
        | ProgramTarget::InitializeRelationField {
            relation: entity,
            aspect,
            field,
            ..
        }
        | ProgramTarget::WriteRelationField {
            relation: entity,
            aspect,
            field,
            ..
        } => {
            summary
                .write_fields
                .push(format!("{entity}.{aspect}.{field}"));
        }
        ProgramTarget::Link { relation, .. } => summary.links_relations.push(relation.clone()),
        ProgramTarget::Unlink { relation, .. } => summary.unlinks_relations.push(relation.clone()),
        ProgramTarget::Emit { effect } => summary.emits_effects.push(effect.clone()),
        ProgramTarget::RemoveAspect { .. } => {}
    }
}
