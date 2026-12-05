use worth_query_declaration::facade::application_schema::{
    ApplicationAuthorizationComparison, ApplicationAuthorizationTraversalMode,
};
use worth_query_installation::facade::{
    ApplicationAuthorizationPath, ApplicationAuthorizationPathEffect,
    ApplicationAuthorizationTraversalDirection,
};
use worth_relational::facade::authorization::{
    RelationalAuthorizationFieldComparison, RelationalAuthorizationFieldConstraint,
    RelationalAuthorizationFieldOperand, RelationalAuthorizationPathPlan,
    RelationalAuthorizationPredicate, RelationalAuthorizationTraversal,
    RelationalAuthorizationTraversalDirection, RelationalAuthorizationTraversalMode,
};

use super::authorization_denial;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryCompiledStepPlan;

pub(crate) fn lower_authorization_path(
    layout: &WorthQueryPrimaryGraphLayout,
    path: &ApplicationAuthorizationPath,
) -> Result<RelationalAuthorizationPathPlan, WorthQueryOperationAuthorizationDenial> {
    let mut traversals = Vec::with_capacity(path.traversals().len());
    for traversal in path.traversals() {
        traversals.push(lower_authorization_traversal(layout, traversal)?);
    }
    let mut predicates = Vec::with_capacity(path.predicates().len());
    for predicate in path.predicates() {
        let entity_kind = layout.entity_kind(predicate.entity()).ok_or_else(|| {
            authorization_denial(
                predicate.entity(),
                "authorization predicate kind is not installed",
            )
        })?;
        let field = layout
            .field_locator(predicate.entity(), predicate.aspect(), predicate.field())
            .cloned()
            .ok_or_else(|| {
                authorization_denial(
                    predicate.field(),
                    "authorization predicate field is not installed",
                )
            })?;
        predicates.push(RelationalAuthorizationPredicate::compare(
            predicate.traversal_ordinal(),
            entity_kind,
            field,
            lower_comparison(predicate.comparison()),
            predicate.value().clone(),
        ));
    }
    let mut constraints = Vec::with_capacity(path.field_constraints().len());
    for constraint in path.field_constraints() {
        constraints.push(RelationalAuthorizationFieldConstraint::new(
            operand(
                layout,
                constraint.traversal_ordinal(),
                constraint.entity(),
                constraint.aspect(),
                constraint.field(),
            )?,
            lower_comparison(constraint.comparison()),
            // The admitted principal is path position 0.
            operand(
                layout,
                0,
                path.principal_entity(),
                constraint.principal_aspect(),
                constraint.principal_field(),
            )?,
        ));
    }
    let plan = RelationalAuthorizationPathPlan::new(traversals, predicates)
        .with_field_constraints(constraints);
    Ok(match path.effect() {
        ApplicationAuthorizationPathEffect::Allow => plan,
        ApplicationAuthorizationPathEffect::Deny => plan.requiring_complete_transitive(),
    })
}

fn operand(
    layout: &WorthQueryPrimaryGraphLayout,
    ordinal: usize,
    entity: &str,
    aspect: &str,
    field: &str,
) -> Result<RelationalAuthorizationFieldOperand, WorthQueryOperationAuthorizationDenial> {
    let kind = layout.entity_kind(entity).ok_or_else(|| {
        authorization_denial(entity, "authorization constraint kind is not installed")
    })?;
    let locator = layout
        .field_locator(entity, aspect, field)
        .cloned()
        .ok_or_else(|| {
            authorization_denial(field, "authorization constraint field is not installed")
        })?;
    Ok(RelationalAuthorizationFieldOperand::new(
        ordinal, kind, locator,
    ))
}

const fn lower_comparison(
    comparison: ApplicationAuthorizationComparison,
) -> RelationalAuthorizationFieldComparison {
    match comparison {
        ApplicationAuthorizationComparison::Equal => RelationalAuthorizationFieldComparison::Equal,
        ApplicationAuthorizationComparison::AtMost => {
            RelationalAuthorizationFieldComparison::AtMost
        }
        ApplicationAuthorizationComparison::AtLeast => {
            RelationalAuthorizationFieldComparison::AtLeast
        }
        ApplicationAuthorizationComparison::StrictlyLess => {
            RelationalAuthorizationFieldComparison::StrictlyLess
        }
        ApplicationAuthorizationComparison::StrictlyGreater => {
            RelationalAuthorizationFieldComparison::StrictlyGreater
        }
    }
}

/// One path of `ability`'s policy: a materialized ability's single path
/// reads its maintained materialization (#777), and evaluation falls back to
/// the steps whenever the materialization cannot answer.
pub fn lower_ability_path(
    layout: &WorthQueryPrimaryGraphLayout,
    ability: &str,
    path: &ApplicationAuthorizationPath,
) -> Result<RelationalAuthorizationPathPlan, WorthQueryOperationAuthorizationDenial> {
    let lowered = lower_authorization_path(layout, path)?;
    Ok(match layout.materialization(ability) {
        Some(index) => lowered.reading_materialization(index),
        None => lowered,
    })
}

pub fn lower_authorization_traversal(
    layout: &WorthQueryPrimaryGraphLayout,
    traversal: &worth_query_declaration::facade::application_schema::ApplicationAuthorizationTraversal,
) -> Result<RelationalAuthorizationTraversal, WorthQueryOperationAuthorizationDenial> {
    let relation = layout.relation(traversal.relation()).ok_or_else(|| {
        authorization_denial(
            traversal.relation(),
            "authorization relation is not installed",
        )
    })?;
    let from = layout.entity_kind(traversal.from()).ok_or_else(|| {
        authorization_denial(
            traversal.from(),
            "authorization source kind is not installed",
        )
    })?;
    let to = layout.entity_kind(traversal.to()).ok_or_else(|| {
        authorization_denial(traversal.to(), "authorization target kind is not installed")
    })?;
    if relation.from != from || relation.to != to {
        return Err(authorization_denial(
            traversal.relation(),
            "authorization traversal endpoints changed",
        ));
    }
    let direction = match traversal.direction() {
        ApplicationAuthorizationTraversalDirection::Forward => {
            RelationalAuthorizationTraversalDirection::Forward
        }
        ApplicationAuthorizationTraversalDirection::Reverse => {
            RelationalAuthorizationTraversalDirection::Reverse
        }
    };
    let mode = match traversal.mode() {
        ApplicationAuthorizationTraversalMode::Single => RelationalAuthorizationTraversalMode::Single,
        ApplicationAuthorizationTraversalMode::Transitive {
            include_self,
            max_depth,
        } => RelationalAuthorizationTraversalMode::Transitive {
            include_self,
            max_depth: max_depth.maximum(),
        },
        ApplicationAuthorizationTraversalMode::All => RelationalAuthorizationTraversalMode::All,
    };
    let lowered = RelationalAuthorizationTraversal::with_mode(relation.kind, from, to, direction, mode);
    // The compiled step: a declared closure, or the end a declared degree
    // bound fixes. Either reaches the same set as the walk.
    Ok(match layout.compile_step(relation, direction, mode) {
        WorthQueryCompiledStepPlan::Indexed(index) => lowered.reading_reachability_index(index),
        WorthQueryCompiledStepPlan::Live(side) => lowered.reading_from(side),
    })
}
