//! Invariants, managed indexes and authorization topology, each read
//! straight from its declaration member.

use worth_query_declaration::facade::application_schema::{
    ApplicationInvariantEnforcement, ApplicationSchemaMember as Member,
};

use super::super::catalog::{
    AbilityPolicyDescriptor, AuthorizationCatalog, IndexDescriptor, InvariantDescriptor,
    PrincipalBindingDescriptor,
};

pub(super) fn invariants(members: &[Member]) -> Vec<InvariantDescriptor> {
    let mut invariants: Vec<_> = members
        .iter()
        .filter_map(|member| match member {
            Member::ApplicationInvariant {
                invariant,
                major,
                minor,
                execution_point,
                enforcement,
                provider,
                cost_posture,
                ..
            } => Some(InvariantDescriptor {
                name: invariant.clone(),
                major: *major,
                minor: *minor,
                execution_point: execution_point.canonical_token().to_owned(),
                enforcement: match enforcement {
                    ApplicationInvariantEnforcement::BlockCommit => "BlockCommit",
                    ApplicationInvariantEnforcement::BlockPublication => "BlockPublication",
                }
                .to_owned(),
                provider: provider.clone(),
                cost_posture: cost_posture.canonical_name().to_owned(),
            }),
            _ => None,
        })
        .collect();
    invariants.sort_by(|a, b| (&a.name, a.major, a.minor).cmp(&(&b.name, b.major, b.minor)));
    invariants
}

/// Each index as its installed definition states it: nothing is inferred
/// from the provider's name.
pub(super) fn managed_indexes(members: &[Member]) -> Vec<IndexDescriptor> {
    let mut indexes: Vec<_> = members
        .iter()
        .filter_map(|member| {
            let Member::ManagedIndex { definition } = member else {
                return None;
            };
            let parts = definition.parts();
            let probe = parts.probe.parts();
            Some(IndexDescriptor {
                name: parts.name.clone(),
                entity: parts.entity.clone(),
                provider: parts.provider.clone(),
                provider_version: parts.provider_version,
                semantic_version: parts.semantic_version,
                structure: parts.structure.canonical_token().to_owned(),
                membership: parts.membership.canonical_token().to_owned(),
                probe_type: probe.binding.as_str().to_owned(),
                probe_scalar_family: format!("{:?}", probe.scalar_family),
                maintenance: definition.maintenance().canonical_token().to_owned(),
                has_refinement: definition.refinement().is_some(),
            })
        })
        .collect();
    indexes.sort_by(|a, b| a.name.cmp(&b.name));
    indexes
}

pub(super) fn authorization(members: &[Member]) -> AuthorizationCatalog {
    let mut catalog = AuthorizationCatalog::default();
    for member in members {
        match member {
            Member::Policy { policy } => catalog.policies.push(policy.clone()),
            Member::Ability {
                ability,
                scope_entity,
            } => {
                catalog
                    .abilities
                    .push((ability.clone(), scope_entity.clone()));
            }
            Member::AbilityPolicy {
                ability,
                scope_entity,
                policy,
                paths,
            } => {
                catalog.ability_policies.push(AbilityPolicyDescriptor {
                    ability: ability.clone(),
                    scope_entity: scope_entity.clone(),
                    policy: policy.clone(),
                    path_count: paths.len(),
                    step_plans: paths
                        .iter()
                        .map(|path| super::step_plans::describe(members, path))
                        .collect(),
                    materialization: members.iter().find_map(|member| match member {
                        Member::AbilityMaterialization {
                            ability: declared,
                            index,
                            ..
                        } if declared == ability => Some(index.clone()),
                        _ => None,
                    }),
                });
            }
            Member::PrincipalBinding {
                binding,
                mapping_entity,
                target_relation,
                principal_entity,
                ..
            } => catalog.principal_bindings.push(PrincipalBindingDescriptor {
                binding: binding.clone(),
                mapping_entity: mapping_entity.clone(),
                principal_entity: principal_entity.clone(),
                target_relation: target_relation.clone(),
            }),
            _ => {}
        }
    }
    catalog.policies.sort();
    catalog.abilities.sort();
    catalog.ability_policies.sort();
    catalog.principal_bindings.sort();
    catalog
}
