//! Check the typed shorthand against the same Source meaning Native admits.
use super::{denied, Denial, Kind};
use worth_query_declaration::facade::{
    application_query::{
        ApplicationManagedIndexSourceScope, ApplicationQueryRootPathSourceKind,
        ApplicationQueryRootPathTraversal, ErasedApplicationManagedIndexDefinition,
        ErasedApplicationQueryDefinition, RelationDirection,
    },
    application_schema::{
        ApplicationDerivedRelationNode, ApplicationDerivedRelationSourceKind,
        ApplicationSchemaMember,
    },
};

pub(super) fn check(
    index: &ErasedApplicationManagedIndexDefinition,
    source: &ErasedApplicationQueryDefinition,
    members: &[ApplicationSchemaMember],
    expected: &str,
) -> Result<(), Denial> {
    let invalid = || denied(Kind::ManagedIndexSourceUnsupported, &index.parts().name);
    if index.parts().source.scope != ApplicationManagedIndexSourceScope::OrderedPredecessor {
        return Err(invalid());
    }
    let [path] = source.root_paths() else {
        return Err(invalid());
    };
    let [step] = path.steps() else {
        return Err(invalid());
    };
    if !path.guards().is_empty()
        || step.source_kind() != ApplicationQueryRootPathSourceKind::Derived
        || step.traversal() != ApplicationQueryRootPathTraversal::OneHop
        || step.direction() != RelationDirection::Forward
    {
        return Err(invalid());
    }
    let expression = members
        .iter()
        .find_map(|member| match member {
            ApplicationSchemaMember::DerivedRelation { definition }
                if definition.parts().relation == step.relation() =>
            {
                Some(&definition.parts().expression)
            }
            _ => None,
        })
        .ok_or_else(invalid)?;
    let Some(ApplicationDerivedRelationNode::OrderedEvents { predecessor, .. }) =
        expression.nodes.last()
    else {
        return Err(invalid());
    };
    match expression.nodes.get(*predecessor) {
        Some(ApplicationDerivedRelationNode::Source(relation))
            if relation.kind == ApplicationDerivedRelationSourceKind::Stored
                && relation.relation == expected =>
        {
            Ok(())
        }
        _ => Err(invalid()),
    }
}
