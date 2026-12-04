//! Deep recursion in an authorization rule needs a maintained closure.
//!
//! A transitive step walks its relation live up to its depth. Up to
//! `UNINDEXED_TRANSITIVE_DEPTH_CEILING` hops that walk is a bounded plan; a
//! deeper step must recurse over a relation that declares a reachability
//! closure (`recursive(index = .., max_depth = .., max_pairs = ..)`), which
//! the step then reads instead. A deeper step over an undeclared relation is
//! refused here, before installation, naming the relation and the rule.
//!
//! Every authored traversal is checked: ability paths, every graph rule of a
//! capability's composition (allow, deny, conflict, separation of duty,
//! distinct actor) and a capability's rooted resource path.
use super::super::authorization_policy::ApplicationAuthorizationTraversalMode;
use super::super::{
    ApplicationAuthorizationTraversal, ApplicationSchemaDeclarationDenial, ApplicationSchemaMember,
    UNINDEXED_TRANSITIVE_DEPTH_CEILING,
};

pub(in crate::application_schema) fn validate(
    members: &[ApplicationSchemaMember],
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    for member in members {
        for (rule, traversal) in authored_traversals(member) {
            check(members, &rule, traversal)?;
        }
    }
    Ok(())
}

/// Every traversal one member authors, with the rule that names it.
fn authored_traversals(
    member: &ApplicationSchemaMember,
) -> Vec<(String, &ApplicationAuthorizationTraversal)> {
    match member {
        ApplicationSchemaMember::AbilityPolicy { ability, paths, .. } => paths
            .iter()
            .flat_map(|path| path.traversals())
            .map(|traversal| (format!("ability `{ability}`"), traversal))
            .collect(),
        ApplicationSchemaMember::ApplicationCapability { contract } => {
            let rule = format!("capability `{}`", contract.name());
            let composition = contract.composition();
            let graphs = [
                Some(composition.decision().allow().graph()),
                composition.decision().deny().graph(),
                composition.decision().conflict().graph(),
                composition.actors().separation_of_duty().graph(),
                composition.actors().distinct_actor().graph(),
            ];
            graphs
                .into_iter()
                .flatten()
                .flat_map(|graph| graph.requirements())
                .flat_map(|requirement| requirement.clauses())
                .flat_map(|clause| clause.path().traversals())
                .chain(contract.target().resource_path().traversals())
                .map(|traversal| (rule.clone(), traversal))
                .collect()
        }
        _ => Vec::new(),
    }
}

fn check(
    members: &[ApplicationSchemaMember],
    rule: &str,
    traversal: &ApplicationAuthorizationTraversal,
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    let ApplicationAuthorizationTraversalMode::Transitive { max_depth, .. } = traversal.mode()
    else {
        return Ok(());
    };
    if max_depth.maximum() <= UNINDEXED_TRANSITIVE_DEPTH_CEILING
        || declares_closure(
            members,
            traversal.relation(),
            traversal.from(),
            traversal.to(),
        )
    {
        return Ok(());
    }
    Err(
        ApplicationSchemaDeclarationDenial::RecursiveAuthorizationRelationRequiresIndex {
            relation: traversal.relation().to_owned(),
            rule: rule.to_owned(),
            max_depth: max_depth.maximum(),
        },
    )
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
