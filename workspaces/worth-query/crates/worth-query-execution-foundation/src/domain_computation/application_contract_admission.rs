//! Execution-side consumption of installed application read and program meaning.

use std::collections::BTreeSet;

use worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus;
use worth_query_installation::facade::{
    ApplicationOperationDecisionReadTarget, ApplicationOperationProgramTarget,
    WorthQueryCompiledApplicationOperationContracts, WorthQueryOperationGraphReadContract,
    WorthQueryOperationGraphReadScope, WorthQueryOperationTouchScope,
};

pub fn graph_reads_admit_target(
    contract: &WorthQueryOperationGraphReadContract,
    target: &ApplicationOperationDecisionReadTarget,
) -> bool {
    installed_read_scope_position(contract, target).is_some()
}

pub fn installed_read_scope_position(
    contract: &WorthQueryOperationGraphReadContract,
    target: &ApplicationOperationDecisionReadTarget,
) -> Option<(usize, usize)> {
    let (role, scope, _) = match target {
        ApplicationOperationDecisionReadTarget::Field { entity, aspect, .. }
        | ApplicationOperationDecisionReadTarget::RelationField {
            relation: entity,
            aspect,
            ..
        } => contract
            .field_read_scopes(entity, aspect)
            .find(|(_, _, scope)| read_scope_admits_target(scope, target))?,
        _ => contract
            .read_scopes_with_positions()
            .find(|(_, _, scope)| read_scope_admits_target(scope, target))?,
    };
    Some((role, scope))
}

pub fn graph_reads_exactly_match_targets(
    contract: &WorthQueryOperationGraphReadContract,
    targets: &[ApplicationOperationDecisionReadTarget],
) -> bool {
    let unique = targets.iter().collect::<BTreeSet<_>>();
    unique.len() == targets.len()
        && contract
            .roles()
            .iter()
            .flat_map(|role| role.read_scopes())
            .all(|scope| {
                let count = match scope {
                    WorthQueryOperationGraphReadScope::Entity(_)
                    | WorthQueryOperationGraphReadScope::Relation(_)
                    | WorthQueryOperationGraphReadScope::RelationField(_) => Some(1),
                    WorthQueryOperationGraphReadScope::NativeProjection(scope) => {
                        scope.atomic_field_count()
                    }
                    WorthQueryOperationGraphReadScope::Components(_)
                    | WorthQueryOperationGraphReadScope::DerivedSource(_) => None,
                };
                count.is_some_and(|count| {
                    targets
                        .iter()
                        .filter(|target| read_scope_admits_target(scope, target))
                        .count()
                        == count
                })
            })
        && targets
            .iter()
            .all(|target| graph_reads_admit_target(contract, target))
}

pub fn application_contract_admits_program_target(
    contracts: &WorthQueryCompiledApplicationOperationContracts,
    target: &ApplicationOperationProgramTarget,
) -> bool {
    match target {
        ApplicationOperationProgramTarget::Emit { effect } => contracts
            .emissions()
            .emissions()
            .iter()
            .any(|emission| emission.effect() == effect),
        _ => contracts
            .touches()
            .scopes()
            .iter()
            .any(|scope| touch_scope_admits_target(scope, target)),
    }
}

pub fn application_contract_admits_initial_field(
    contracts: &WorthQueryCompiledApplicationOperationContracts,
    field: &ApplicationFieldBindingLocus,
) -> bool {
    contracts
        .touches()
        .scopes()
        .iter()
        .any(|scope| match scope {
            WorthQueryOperationTouchScope::InitializeField(scope)
            | WorthQueryOperationTouchScope::WriteField(scope) => {
                field_scope_matches(scope, field.entity(), field.aspect(), field.field())
            }
            _ => false,
        })
}

pub fn application_contract_exactly_matches_program_targets(
    contracts: &WorthQueryCompiledApplicationOperationContracts,
    targets: &[ApplicationOperationProgramTarget],
) -> bool {
    let installed_count =
        contracts.touches().scopes().len() + contracts.emissions().emissions().len();
    installed_count == targets.len()
        && application_contract_contains_program_targets(contracts, targets)
}

pub fn application_contract_contains_program_targets(
    contracts: &WorthQueryCompiledApplicationOperationContracts,
    targets: &[ApplicationOperationProgramTarget],
) -> bool {
    let unique = targets.iter().collect::<BTreeSet<_>>();
    unique.len() == targets.len()
        && targets
            .iter()
            .all(|target| application_contract_admits_program_target(contracts, target))
}

fn read_scope_admits_target(
    scope: &WorthQueryOperationGraphReadScope,
    target: &ApplicationOperationDecisionReadTarget,
) -> bool {
    match (scope, target) {
        (
            WorthQueryOperationGraphReadScope::Entity(scope),
            ApplicationOperationDecisionReadTarget::Entity { entity },
        ) => scope.semantic_key() == entity,
        (
            WorthQueryOperationGraphReadScope::NativeProjection(scope),
            ApplicationOperationDecisionReadTarget::Field {
                entity,
                aspect,
                field,
            },
        ) => {
            scope.entity().semantic_key() == entity
                && scope.aspect().as_str() == aspect
                && scope.admits_field_str(field)
        }
        (
            WorthQueryOperationGraphReadScope::Relation(scope),
            ApplicationOperationDecisionReadTarget::Relation { relation, from, to },
        ) => scope.relation() == relation && scope.from() == from && scope.to() == to,
        (
            WorthQueryOperationGraphReadScope::RelationField(scope),
            ApplicationOperationDecisionReadTarget::RelationField {
                relation,
                from,
                to,
                aspect,
                field,
            },
        ) => {
            let owner = scope.relation();
            owner.relation() == relation
                && owner.from() == from
                && owner.to() == to
                && scope.aspect().as_str() == aspect
                && scope.field().as_str() == field
        }
        _ => false,
    }
}

fn touch_scope_admits_target(
    scope: &WorthQueryOperationTouchScope,
    target: &ApplicationOperationProgramTarget,
) -> bool {
    match (scope, target) {
        (
            WorthQueryOperationTouchScope::RemoveAspect(scope),
            ApplicationOperationProgramTarget::RemoveAspect { entity, aspect },
        ) => scope.entity() == entity && scope.contract().key().as_str() == aspect,
        (
            WorthQueryOperationTouchScope::CreateEntity(scope),
            ApplicationOperationProgramTarget::Create { entity },
        )
        | (
            WorthQueryOperationTouchScope::DeleteEntity(scope),
            ApplicationOperationProgramTarget::Delete { entity },
        ) => scope.entity() == entity,
        (
            WorthQueryOperationTouchScope::WriteField(scope),
            ApplicationOperationProgramTarget::Write {
                entity,
                aspect,
                field,
            },
        )
        | (
            WorthQueryOperationTouchScope::InitializeField(scope),
            ApplicationOperationProgramTarget::InitializeField {
                entity,
                aspect,
                field,
            },
        ) => field_scope_matches(scope, entity, aspect, field),
        (
            WorthQueryOperationTouchScope::LinkRelation(scope),
            ApplicationOperationProgramTarget::Link { relation, from, to },
        )
        | (
            WorthQueryOperationTouchScope::UnlinkRelation(scope),
            ApplicationOperationProgramTarget::Unlink { relation, from, to },
        ) => scope.relation() == relation && scope.from() == from && scope.to() == to,
        (
            WorthQueryOperationTouchScope::InitializeRelationField(scope),
            ApplicationOperationProgramTarget::InitializeRelationField {
                relation,
                from,
                to,
                aspect,
                field,
            },
        )
        | (
            WorthQueryOperationTouchScope::WriteRelationField(scope),
            ApplicationOperationProgramTarget::WriteRelationField {
                relation,
                from,
                to,
                aspect,
                field,
            },
        ) => {
            scope.relation().relation() == relation
                && scope.relation().from() == from
                && scope.relation().to() == to
                && scope.contract().key().as_str() == aspect
                && scope.field_path().fields().len() == 1
                && scope.field_path().fields()[0].as_str() == field
        }
        _ => false,
    }
}

fn field_scope_matches(
    scope: &worth_query_installation::facade::WorthQueryOperationFieldTouchScope,
    entity: &str,
    aspect: &str,
    field: &str,
) -> bool {
    scope.entity() == entity
        && scope.contract().key().as_str() == aspect
        && scope
            .field_path()
            .fields()
            .first()
            .is_some_and(|key| key.as_str() == field)
}
