//! Deep recursion in an authorization rule needs a maintained closure.
//!
//! A transitive step walks its relation live up to its depth. Up to
//! `UNINDEXED_TRANSITIVE_DEPTH_CEILING` hops that walk is a bounded plan; a
//! deeper step must recurse over a relation that declares a reachability
//! closure (`recursive(index = .., max_depth = .., max_pairs = ..)`), which
//! the step then reads instead. A deeper step over an undeclared relation is
//! refused here, before installation, naming the relation and the ability.
use super::super::authorization_policy::ApplicationAuthorizationTraversalMode;
use super::super::{
    ApplicationSchemaDeclarationDenial, ApplicationSchemaMember, UNINDEXED_TRANSITIVE_DEPTH_CEILING,
};

pub(super) fn validate(
    members: &[ApplicationSchemaMember],
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    for member in members {
        let ApplicationSchemaMember::AbilityPolicy { ability, paths, .. } = member else {
            continue;
        };
        for traversal in paths.iter().flat_map(|path| path.traversals()) {
            let ApplicationAuthorizationTraversalMode::Transitive { max_depth, .. } =
                traversal.mode()
            else {
                continue;
            };
            if max_depth.maximum() <= UNINDEXED_TRANSITIVE_DEPTH_CEILING
                || declares_closure(
                    members,
                    traversal.relation(),
                    traversal.from(),
                    traversal.to(),
                )
            {
                continue;
            }
            return Err(
                ApplicationSchemaDeclarationDenial::RecursiveAuthorizationRelationRequiresIndex {
                    relation: traversal.relation().to_owned(),
                    ability: ability.clone(),
                    max_depth: max_depth.maximum(),
                },
            );
        }
    }
    Ok(())
}

fn declares_closure(
    members: &[ApplicationSchemaMember],
    relation: &str,
    from: &str,
    to: &str,
) -> bool {
    members.iter().any(|member| {
        matches!(
            member,
            ApplicationSchemaMember::Relation {
                relation: declared,
                from: declared_from,
                to: declared_to,
                integrity,
            } if declared == relation
                && declared_from == from
                && declared_to == to
                && integrity.recursive.is_some()
        )
    })
}
