//! The compiled plan of each authorization path, as installation lowers it.
use worth_query_declaration::facade::application_schema::{
    ApplicationAuthorizationPath, ApplicationAuthorizationStepPlan,
    ApplicationSchemaMember as Member,
};

/// One entry per step of `path`, by the declaration's planning rule.
pub(super) fn describe(members: &[Member], path: &ApplicationAuthorizationPath) -> Vec<String> {
    path.traversals()
        .iter()
        .map(|traversal| {
            let integrity = members.iter().find_map(|member| match member {
                Member::Relation {
                    relation,
                    from,
                    to,
                    integrity,
                } if relation == traversal.relation()
                    && from == traversal.from()
                    && to == traversal.to() =>
                {
                    Some(integrity)
                }
                _ => None,
            });
            let closure = integrity
                .and_then(|integrity| integrity.recursive.as_ref())
                .map(|closure| closure.index.as_str());
            let cardinality = integrity.map_or(
                worth_foundational::RelationCardinality::unbounded(),
                |integrity| integrity.cardinality,
            );
            ApplicationAuthorizationStepPlan::compile(
                closure,
                cardinality,
                traversal.direction(),
                traversal.mode(),
            )
            .describe()
        })
        .collect()
}
