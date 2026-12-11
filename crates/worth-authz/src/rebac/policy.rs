//! Which relations carry rights, which relations withhold them, which
//! multi-hop paths grant or deny them, and how much traversal one decision
//! may do.

use worth_id::SchemaAspectId;

use super::path::{Hop, PathEffect, PathRule};
use crate::facts::{RelationKind, Rights};

/// The default bound on entities one traversal may expand.
pub const DEFAULT_TRAVERSAL_BUDGET: usize = 65_536;

/// How grants flow through the relationship graph.
///
/// Group membership always carries rights from a group to its members,
/// transitively. A grant on an entity also covers every entity that reaches
/// it through the relations named by [`inherit_through`](Self::inherit_through),
/// such as an item inside a granted folder.
///
/// A conflict-of-interest rule ([`deny_on_relation`](Self::deny_on_relation))
/// withholds abilities on a row whose entity points at the audience through
/// a relation, such as a paper's author reviewing it. It is decided while
/// rows are decided and projected, and dominates every allow, however valid
/// each grant and relationship is on its own.
///
/// A [`PathRule`] ([`path`](Self::path)) generalizes both to a bounded chain
/// of hops, each optionally conditioned on a field of the entity it reaches;
/// a matching deny dominates every allow too.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RebacPolicy {
    inheriting: Vec<RelationKind>,
    conflicts: Vec<(RelationKind, Rights)>,
    paths: Vec<PathRule>,
    traversal_budget: usize,
}

impl Default for RebacPolicy {
    fn default() -> Self {
        Self::new()
    }
}

impl RebacPolicy {
    /// Membership only, with [`DEFAULT_TRAVERSAL_BUDGET`].
    pub fn new() -> Self {
        Self {
            inheriting: Vec::new(),
            conflicts: Vec::new(),
            paths: Vec::new(),
            traversal_budget: DEFAULT_TRAVERSAL_BUDGET,
        }
    }

    /// Grants on an entity also cover entities that point at it through
    /// `relation`, transitively.
    #[must_use]
    pub fn inherit_through(mut self, relation: RelationKind) -> Self {
        if let Err(at) = self.inheriting.binary_search(&relation) {
            self.inheriting.insert(at, relation);
        }
        self
    }

    /// Withholds `abilities` on a row whose entity points through
    /// `relation`, directly, at the audience's principal or one of its
    /// groups. Rules on one relation accumulate.
    #[must_use]
    pub fn deny_on_relation(mut self, relation: RelationKind, abilities: Rights) -> Self {
        match self
            .conflicts
            .binary_search_by_key(&relation, |&(rule, _)| rule)
        {
            Ok(at) => {
                if let Some((_, denied)) = self.conflicts.get_mut(at) {
                    *denied = denied.union(abilities);
                }
            }
            Err(at) => self.conflicts.insert(at, (relation, abilities)),
        }
        self
    }

    /// Decides rows by `rule` too: its effect applies to a row whose entity
    /// its hops lead from to the audience.
    #[must_use]
    pub fn path(mut self, rule: PathRule) -> Self {
        self.paths.push(rule);
        self
    }

    /// A traversal that would expand more than `entities` fails closed with
    /// [`Error::TraversalBudgetExceeded`](crate::Error::TraversalBudgetExceeded)
    /// instead of answering.
    #[must_use]
    pub fn with_traversal_budget(mut self, entities: usize) -> Self {
        self.traversal_budget = entities;
        self
    }

    /// The inheriting relations, ascending.
    pub fn inheriting(&self) -> &[RelationKind] {
        &self.inheriting
    }

    /// The conflict-of-interest rules, ascending by relation.
    pub fn conflict_rules(&self) -> &[(RelationKind, Rights)] {
        &self.conflicts
    }

    /// The path rules, in declaration order.
    pub fn path_rules(&self) -> &[PathRule] {
        &self.paths
    }

    /// Every relation a decision under this policy may read: inheriting,
    /// conflict-of-interest and path-rule relations, ascending.
    pub fn deciding_relations(&self) -> Vec<RelationKind> {
        let mut relations: Vec<RelationKind> = (self.inheriting.iter().copied())
            .chain(self.conflicts.iter().map(|&(relation, _)| relation))
            .chain(
                self.paths
                    .iter()
                    .flat_map(|rule| rule.hops().iter().map(|hop| hop.relation())),
            )
            .collect();
        relations.sort_unstable();
        relations.dedup();
        relations
    }

    /// Every aspect a path rule's hop predicate reads: a change to one of
    /// these fields can change which path rules reach a row.
    pub fn deciding_aspects(&self) -> Vec<SchemaAspectId> {
        let mut aspects: Vec<SchemaAspectId> = (self.paths.iter())
            .flat_map(|rule| rule.hops().iter().filter_map(Hop::predicate))
            .map(|predicate| predicate.field().aspect())
            .collect();
        aspects.sort_unstable();
        aspects.dedup();
        aspects
    }

    /// Every ability some path rule can deny.
    pub(super) fn path_deniable(&self) -> Rights {
        self.paths
            .iter()
            .fold(Rights::NONE, |rights, rule| match rule.effect() {
                PathEffect::Deny(denied) => rights.union(denied),
                PathEffect::Allow(_) => rights,
            })
    }

    /// Every ability some conflict-of-interest rule can withhold.
    pub(super) fn conflictable(&self) -> Rights {
        self.conflicts
            .iter()
            .fold(Rights::NONE, |rights, &(_, withheld)| {
                rights.union(withheld)
            })
    }

    pub fn traversal_budget(&self) -> usize {
        self.traversal_budget
    }
}
