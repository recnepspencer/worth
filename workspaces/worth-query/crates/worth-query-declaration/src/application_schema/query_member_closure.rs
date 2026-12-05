use std::collections::BTreeSet;

use crate::application_query::{
    ApplicationQueryAuthorizationRequirement, ApplicationQueryResultShape,
    ApplicationQueryResultTraversalDirection, ErasedApplicationQueryDefinition,
};

use super::{ApplicationSchemaDeclarationDenial, ApplicationSchemaMember};

mod components;
mod disclosure;
mod history;
mod inspection;
mod invariant_source;
mod managed_index;
mod related_predicate;
mod where_filter;

use super::schema_read_closure::{
    entity_exists, field_is_unitless, field_matches, relation_exists,
};

pub(crate) fn validate_application_query_members(
    members: &[ApplicationSchemaMember],
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    let mut names = BTreeSet::new();
    for definition in members.iter().filter_map(query_definition) {
        if !names.insert(definition.name()) {
            return Err(ApplicationSchemaDeclarationDenial::DuplicateApplicationQuery);
        }
        validate_query(definition, members)?;
    }
    history::validate(members)?;
    inspection::validate(members)?;
    managed_index::validate(members)?;
    invariant_source::validate(members)
}

fn query_definition(member: &ApplicationSchemaMember) -> Option<&ErasedApplicationQueryDefinition> {
    match member {
        ApplicationSchemaMember::ApplicationQuery { definition } => Some(definition),
        _ => None,
    }
}

fn validate_query(
    definition: &ErasedApplicationQueryDefinition,
    members: &[ApplicationSchemaMember],
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    if !entity_exists(members, definition.root_entity())
        || !entity_exists(members, definition.scope_entity())
    {
        return Err(ApplicationSchemaDeclarationDenial::MissingApplicationQueryDependency);
    }
    validate_authorization_requirement(definition, members)?;
    disclosure::validate_dependencies(definition, members)?;
    validate_root_selection(definition, members)?;
    validate_orbit(definition, members)?;
    components::validate(definition, members)?;
    validate_result_shape(definition, members)?;
    validate_predicates(definition, members)?;
    where_filter::validate(definition, members)?;
    related_predicate::validate(definition, members)?;
    validate_ordering(definition, members)
}

fn validate_orbit(
    definition: &ErasedApplicationQueryDefinition,
    members: &[ApplicationSchemaMember],
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    let Some(orbit) = definition.orbit() else {
        return Ok(());
    };
    if members.iter().any(|member| {
        matches!(member,
            ApplicationSchemaMember::Relation { relation, from, to, integrity }
                if relation == orbit.relation() && from == orbit.from()
                    && to == orbit.to() && integrity.orbit
        )
    }) {
        Ok(())
    } else {
        Err(ApplicationSchemaDeclarationDenial::InvalidApplicationQuery)
    }
}

fn validate_root_selection(
    definition: &ErasedApplicationQueryDefinition,
    members: &[ApplicationSchemaMember],
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    if definition.root_paths().iter().any(|path| {
        path.start_entity() != definition.scope_entity()
            || path.terminal_entity() != definition.root_entity()
            || (path.steps().is_empty() && definition.component_selection().is_none())
            || !super::root_path_closure::is_closed(path, members)
    }) {
        return Err(ApplicationSchemaDeclarationDenial::InvalidApplicationQuery);
    }
    Ok(())
}

fn validate_result_shape(
    definition: &ErasedApplicationQueryDefinition,
    members: &[ApplicationSchemaMember],
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    if definition.result_shape().result_type() != definition.result_type()
        || definition.result_shape().query_type() != definition.query_type()
        || definition.result_shape().root_entity() != definition.root_entity()
        || !shape_is_closed(members, definition.query_type(), definition.result_shape(), None)
    {
        return Err(ApplicationSchemaDeclarationDenial::InvalidApplicationQuery);
    }
    Ok(())
}

fn validate_predicates(
    definition: &ErasedApplicationQueryDefinition,
    members: &[ApplicationSchemaMember],
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    for predicate in definition.predicates() {
        let (entity, aspect, field) = predicate.field();
        if !field_matches(
            members,
            entity,
            aspect,
            field,
            predicate.scalar_family(),
            None,
            true,
        ) {
            return Err(ApplicationSchemaDeclarationDenial::InvalidApplicationQuery);
        }
        let expected_ok = match predicate.expected() {
            crate::application_query::ApplicationQueryPredicateExpected::Parameter(name) => {
                definition.parameters().iter().any(|parameter| {
                    parameter.name() == name
                        && parameter.scalar_family() == predicate.scalar_family()
                        && !parameter.is_optional()
                })
            }
            crate::application_query::ApplicationQueryPredicateExpected::Value(value) => {
                field_is_unitless(members, entity, aspect, field)
                    && crate::application_query::predicate_literal_is_valid(
                        value,
                        predicate.scalar_family(),
                    )
            }
        };
        if !expected_ok {
            return Err(ApplicationSchemaDeclarationDenial::InvalidApplicationQuery);
        }
    }
    Ok(())
}

fn validate_ordering(
    definition: &ErasedApplicationQueryDefinition,
    members: &[ApplicationSchemaMember],
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    for ordering in definition.ordering() {
        let (entity, aspect, field) = ordering.field();
        if !field_matches(
            members,
            entity,
            aspect,
            field,
            ordering.scalar_family(),
            None,
            false,
        ) {
            return Err(ApplicationSchemaDeclarationDenial::InvalidApplicationQuery);
        }
    }
    Ok(())
}

fn validate_authorization_requirement(
    definition: &ErasedApplicationQueryDefinition,
    members: &[ApplicationSchemaMember],
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    let authorization = definition.authorization();
    let (Some(ability), Some(scope_entity)) =
        (authorization.ability(), authorization.scope_entity())
    else {
        return Ok(());
    };
    let expected_scope = match authorization {
        ApplicationQueryAuthorizationRequirement::RowAbility { .. } => definition.root_entity(),
        _ => definition.scope_entity(),
    };
    if scope_entity != expected_scope
        || !members.iter().any(|member| {
            matches!(
                member,
                ApplicationSchemaMember::Ability {
                    ability: installed,
                    scope_entity: installed_scope,
                } if installed == ability && installed_scope == scope_entity
            )
        })
    {
        return Err(ApplicationSchemaDeclarationDenial::MissingAbilityDependency);
    }
    if members.iter().any(|member| {
        matches!(
            member,
            ApplicationSchemaMember::AbilityPolicy {
                ability: installed,
                scope_entity: installed_scope,
                ..
            } if installed == ability && installed_scope == scope_entity
        )
    }) {
        Ok(())
    } else {
        Err(ApplicationSchemaDeclarationDenial::MissingAbilityPolicyDependency)
    }
}

fn shape_is_closed(
    members: &[ApplicationSchemaMember],
    query_type: &str,
    shape: &ApplicationQueryResultShape,
    incoming: Option<&crate::application_query::ApplicationQueryResultRelation>,
) -> bool {
    shape.query_type() == query_type
        && entity_exists(members, shape.root_entity())
        && shape.fields().iter().all(|field| {
            field.query_type() == query_type
                && if field.is_relation_field() {
                    incoming.is_some_and(|incoming| payload_projection_matches(members, incoming, field))
                } else {
                    field.entity() == shape.root_entity() && result_field_matches(members, field)
                }
        })
        && shape.relations().iter().all(|relation| {
            relation.query_type() == query_type
                && relation_shape_endpoints_match(relation, shape)
                && relation_exists(members, relation.relation(), relation.from(), relation.to())
                && relation.predicate().is_none_or(|predicate| {
                    predicate.entity() == relation.nested_shape().root_entity()
                        && predicate.field().is_none_or(|(entity, aspect, field)| {
                            field_matches(
                                members,
                                entity,
                                aspect,
                                field,
                                predicate.scalar_family(),
                                None,
                                true,
                            )
                        })
                })
                && shape_is_closed(members, query_type, relation.nested_shape(), Some(relation))
        })
}

fn payload_projection_matches(
    members: &[ApplicationSchemaMember],
    incoming: &crate::application_query::ApplicationQueryResultRelation,
    projected: &crate::application_query::ApplicationQueryResultField,
) -> bool {
    projected.presence() == crate::application_query::ApplicationQueryResultFieldPresence::Required
        && projected.entity() == incoming.relation()
        && members.iter().any(|member| {
            let ApplicationSchemaMember::RelationAspect { definition } = member else { return false };
            let parts = definition.parts();
            parts.relation == projected.entity() && parts.from == incoming.from()
                && parts.to == incoming.to() && parts.aspect == projected.aspect()
                && parts.fields.iter().any(|field| {
                    field.field == projected.field() && field.scalar_family == projected.scalar_family()
                        && field.value_type == projected.value_type()
                        && field.presence == projected.presence().schema_presence()
                })
        })
}

fn result_field_matches(
    members: &[ApplicationSchemaMember],
    expected: &crate::application_query::ApplicationQueryResultField,
) -> bool {
    if expected.presence() == crate::application_query::ApplicationQueryResultFieldPresence::OptionalAspect
        && !members.iter().any(|m| matches!(m, ApplicationSchemaMember::Aspect { entity, aspect, absence: worth_foundational::facade::AbsenceLaw::Optional, .. }
            if entity == expected.entity() && aspect == expected.aspect())) { return false; }
    members.iter().any(|member| {
        matches!(
            member,
            ApplicationSchemaMember::Field {
                entity,
                aspect,
                field,
                scalar_family,
                value_type,
                presence,
                ..
            } if entity == expected.entity()
                && aspect == expected.aspect()
                && field == expected.field()
                && *scalar_family == expected.scalar_family()
                && value_type == expected.value_type()
                && *presence == expected.presence().schema_presence()
        )
    })
}

fn relation_shape_endpoints_match(
    relation: &crate::application_query::ApplicationQueryResultRelation,
    parent: &ApplicationQueryResultShape,
) -> bool {
    let child = relation.nested_shape();
    match relation.direction() {
        ApplicationQueryResultTraversalDirection::Forward => {
            relation.from() == parent.root_entity() && relation.to() == child.root_entity()
        }
        ApplicationQueryResultTraversalDirection::Reverse => {
            relation.to() == parent.root_entity() && relation.from() == child.root_entity()
        }
    }
}

#[cfg(test)]
#[path = "query_member_closure_tests.rs"]
mod tests;
