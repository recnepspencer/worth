//! What of a draft moves who may do what, by the Home's authorization-impact
//! analysis of its installed declaration.
//!
//! A change moves an authority rule where the rule's grant, principal or path
//! runs through it: a membership or link a path traverses, a grant record, the
//! principal, or a record a path passes through (arrives at and leaves again, in
//! the direction each step is followed), whose fields its conditions test. A record a path only ends at is the scope asked about, and changing it
//! changes nobody's access to anything else.

use std::collections::BTreeMap;

use worth_query_declaration::facade::application_schema::{
    ApplicationAuthorizationTraversalDirection as Direction, ApplicationSchemaMember,
};
use worth_query_execution::facade::branch_merge::{
    WorthQueryAuthorityChange, WorthQueryAuthorizationImpact, WorthQueryMergePreview,
    WorthQueryPreviewOutcome, WorthQueryReviewPacket, WorthQuerySemanticChange,
};

use super::decision::BranchOperation;
use crate::program::InstallableProgram;

use crate::audit::{
    WorthQueryEntityImpact, WorthQueryImpactDependency as Dependency, WorthQueryImpactRole as Role,
    WorthQueryRelationEdge,
};

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// `preview`, with what of it moves who may do what.
    pub(super) fn impacted(&self, preview: WorthQueryMergePreview) -> WorthQueryMergePreview {
        let impact = authorization_impact(self.members(), preview.changes());
        preview.with_authorization_impact(impact)
    }

    /// `outcome`'s preview, with what of it moves who may do what.
    pub(super) fn impacted_outcome(
        &self,
        outcome: WorthQueryPreviewOutcome,
    ) -> WorthQueryPreviewOutcome {
        match outcome {
            WorthQueryPreviewOutcome::Preview(preview) => {
                WorthQueryPreviewOutcome::Preview(self.impacted(preview))
            }
            WorthQueryPreviewOutcome::AlreadyCurrent => WorthQueryPreviewOutcome::AlreadyCurrent,
        }
    }

    /// `packet`, with what of its sealed changes moves who may do what.
    pub(super) fn impacted_packet(&self, packet: WorthQueryReviewPacket) -> WorthQueryReviewPacket {
        let impact = authorization_impact(self.members(), packet.changes());
        packet.with_authorization_impact(impact)
    }

    fn members(&self) -> &[ApplicationSchemaMember] {
        self.graph
            .installed_schema()
            .installed_declaration()
            .members()
    }
}

/// Every change of `changes` that moves an installed authority rule.
fn authorization_impact(
    members: &[ApplicationSchemaMember],
    changes: &[WorthQuerySemanticChange],
) -> Option<WorthQueryAuthorizationImpact> {
    let mut impacts = Impacts {
        members,
        of: BTreeMap::new(),
    };
    let mut moved = Vec::new();
    for change in changes {
        let rules = impacts.rules_moved_by(change);
        if !rules.is_empty() {
            moved.push(WorthQueryAuthorityChange::new(change.clone(), rules));
        }
    }
    WorthQueryAuthorizationImpact::of(moved)
}

/// The impact of each entity kind asked about, analysed once.
struct Impacts<'m> {
    members: &'m [ApplicationSchemaMember],
    of: BTreeMap<String, WorthQueryEntityImpact>,
}

impl Impacts<'_> {
    fn rules_moved_by(&mut self, change: &WorthQuerySemanticChange) -> Vec<String> {
        let mut rules = Vec::new();
        match change {
            WorthQuerySemanticChange::Entity { entity, .. }
            | WorthQuerySemanticChange::Field { entity, .. }
            | WorthQuerySemanticChange::SecretField { entity, .. } => {
                if let Some(kind) = entity.kind() {
                    let impact = self.impact(kind);
                    let passed = impact
                        .dependencies()
                        .iter()
                        .filter(|one| passes_through(kind, one, impact.dependencies()));
                    rules.extend(passed.map(rule_name));
                }
            }
            WorthQuerySemanticChange::Relation {
                relation, from, to, ..
            }
            | WorthQuerySemanticChange::RelationField {
                kind: relation,
                from,
                to,
                ..
            } => {
                for kind in [from.kind(), to.kind()].into_iter().flatten() {
                    let impact = self.impact(kind);
                    let traversed = impact.dependencies().iter().filter(|one| {
                        role_edge(role(one)).is_some_and(|edge| edge.relation() == relation)
                    });
                    rules.extend(traversed.map(rule_name));
                }
            }
            WorthQuerySemanticChange::Workflow { .. } | WorthQuerySemanticChange::Naming { .. } => {
            }
        }
        rules.sort_unstable();
        rules.dedup();
        rules
    }

    fn impact(&mut self, kind: &str) -> &WorthQueryEntityImpact {
        let members = self.members;
        self.of
            .entry(kind.to_owned())
            .or_insert_with(|| WorthQueryEntityImpact::in_members(members, kind))
    }
}

/// Whether `dependency` runs through records of `kind`: they are its grants or
/// its principal, or one of its paths arrives at them and leaves again.
fn passes_through(kind: &str, dependency: &Dependency, all: &[Dependency]) -> bool {
    match role(dependency) {
        Role::GrantEntity | Role::PrincipalEntity => true,
        arriving if arrives_at(arriving) == Some(kind) => all
            .iter()
            .any(|other| same_rule(dependency, other) && leaves_from(role(other)) == Some(kind)),
        _ => false,
    }
}

/// The kind of record a step of a rule arrives at: a traversal's far end, as it
/// is followed, or the resource a grant's head relation names.
fn arrives_at(role: &Role) -> Option<&str> {
    match role {
        Role::Traversal { edge, direction } => Some(match direction {
            Direction::Forward => edge.to(),
            Direction::Reverse => edge.from(),
        }),
        Role::ResourceHead(edge) => Some(edge.to()),
        _ => None,
    }
}

/// The kind of record a traversal of a rule leaves, as it is followed.
fn leaves_from(role: &Role) -> Option<&str> {
    match role {
        Role::Traversal { edge, direction } => Some(match direction {
            Direction::Forward => edge.from(),
            Direction::Reverse => edge.to(),
        }),
        _ => None,
    }
}

fn role(dependency: &Dependency) -> &Role {
    match dependency {
        Dependency::Capability { role, .. } | Dependency::AbilityPolicy { role, .. } => role,
    }
}

fn role_edge(role: &Role) -> Option<&WorthQueryRelationEdge> {
    match role {
        Role::ResourceHead(edge) | Role::TargetRelation(edge) | Role::Traversal { edge, .. } => {
            Some(edge)
        }
        Role::GrantEntity | Role::ScopeEntity | Role::PrincipalEntity => None,
    }
}

fn same_rule(one: &Dependency, other: &Dependency) -> bool {
    rule_name(one) == rule_name(other)
}

/// The installed rule a dependency is of, as a reviewer reads it.
fn rule_name(dependency: &Dependency) -> String {
    match dependency {
        Dependency::Capability {
            capability,
            operation,
            ..
        } => format!("capability {capability} of {operation}"),
        Dependency::AbilityPolicy {
            ability,
            scope_entity,
            policy,
            ..
        } => format!("{ability} on {scope_entity} by {policy}"),
    }
}
