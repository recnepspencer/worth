//! Opt-in full materialization of an ability is refused unless the ability's
//! allow path can be materialized exactly.
//!
//! The materialized index holds the closure of the path's product graph,
//! whose closure steps are unbounded. A transitive step equals its unbounded
//! closure only when every shortest path is within the step's depth. A
//! relation's own `recursive(..)` closure is exact only while that holds (a
//! deeper shortest path puts it over budget), and evaluation reads the
//! materialization only while every covering closure is exact. So every
//! transitive step must recurse over such a relation with a declared depth
//! no deeper than the step.
use super::super::authorization_policy::{
    ApplicationAuthorizationPathEffect, ApplicationAuthorizationTraversalMode as Mode,
};
use super::super::{
    ApplicationAuthorizationPath, ApplicationSchemaDeclarationDenial, ApplicationSchemaMember,
};
use std::collections::BTreeSet;

/// Most steps a materialized ability's path may take.
pub(in crate::application_schema) const MATERIALIZED_ABILITY_MAXIMUM_STEPS: usize = 16;

pub(in crate::application_schema) fn validate(
    members: &[ApplicationSchemaMember],
) -> Result<(), ApplicationSchemaDeclarationDenial> {
    let mut names: BTreeSet<&str> = members
        .iter()
        .filter_map(|member| match member {
            ApplicationSchemaMember::Relation { integrity, .. } => integrity
                .recursive
                .as_ref()
                .map(|recursion| recursion.index.as_str()),
            _ => None,
        })
        .collect();
    let mut materialized = BTreeSet::new();
    for member in members {
        let ApplicationSchemaMember::AbilityMaterialization {
            ability,
            index,
            max_pairs,
        } = member
        else {
            continue;
        };
        let refuse = |reason| {
            Err(
                ApplicationSchemaDeclarationDenial::InvalidAbilityMaterialization {
                    ability: ability.clone(),
                    reason,
                },
            )
        };
        if index.is_empty()
            || !index
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
        {
            return refuse("the index name must be ASCII letters, digits, `_`, `-` or `.`");
        }
        if *max_pairs == 0 {
            return refuse("max_pairs must admit at least one pair");
        }
        if !names.insert(index.as_str()) {
            return refuse("the index name is already declared by another closure or ability");
        }
        if !materialized.insert(ability.as_str()) {
            return refuse("the ability is materialized twice");
        }
        let mut policies = members.iter().filter_map(|member| match member {
            ApplicationSchemaMember::AbilityPolicy {
                ability: declared,
                paths,
                ..
            } if declared == ability => Some(paths),
            _ => None,
        });
        let (Some(paths), None) = (policies.next(), policies.next()) else {
            return refuse("the ability must have exactly one policy");
        };
        let [path] = paths.as_slice() else {
            return refuse("the ability's policy must have exactly one path");
        };
        if let Err(reason) = path_shape(members, path) {
            return refuse(reason);
        }
    }
    Ok(())
}

fn path_shape(
    members: &[ApplicationSchemaMember],
    path: &ApplicationAuthorizationPath,
) -> Result<(), &'static str> {
    if path.effect() != ApplicationAuthorizationPathEffect::Allow {
        return Err("the path must allow");
    }
    if !path.predicates().is_empty() || !path.field_constraints().is_empty() {
        return Err("the path must carry no conditions");
    }
    if path.traversals().is_empty() {
        return Err("the path must take at least one step");
    }
    // The relational materialization admits at most 16 steps
    // (`MATERIALIZED_PATH_MAXIMUM_STEPS`); refuse here, by name, rather than
    // at installation.
    if path.traversals().len() > MATERIALIZED_ABILITY_MAXIMUM_STEPS {
        return Err("the path must take at most 16 steps");
    }
    for traversal in path.traversals() {
        match traversal.mode() {
            Mode::Single => {}
            Mode::All => return Err("a universal step cannot be materialized"),
            Mode::Transitive { max_depth, .. } => {
                let declared = members.iter().find_map(|member| match member {
                    ApplicationSchemaMember::Relation {
                        relation,
                        from,
                        to,
                        integrity,
                    } if relation == traversal.relation()
                        && from == traversal.from()
                        && to == traversal.to() =>
                    {
                        integrity
                            .recursive
                            .as_ref()
                            .map(|recursion| recursion.max_depth)
                    }
                    _ => None,
                });
                match declared {
                    None => {
                        return Err("a transitive step recurses over a relation without a closure")
                    }
                    Some(depth) if depth > max_depth.maximum() => {
                        return Err("a transitive step is shallower than its relation's closure");
                    }
                    Some(_) => {}
                }
            }
        }
    }
    Ok(())
}
