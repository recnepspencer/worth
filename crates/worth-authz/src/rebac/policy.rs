//! Which relations carry rights, which relations withhold them, which
//! multi-hop paths grant or deny them, and how much traversal one decision
//! may do.

use worth_id::{SchemaAspectId, TableId};

use super::abilities::AbilityTable;
use super::path::{Hop, PathEffect, PathRule};
use crate::facts::{RelationKind, Rights};
use crate::kernel::Mask;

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
///
/// A decision holds only the domain abilities the policy declares
/// ([`with_abilities`](Self::with_abilities)); a program's policy declares
/// every ability the program does. A grant of an undeclared domain ability
/// opens nothing, and a request needing one is never allowed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RebacPolicy {
    abilities: AbilityTable,
    inheriting: Vec<RelationKind>,
    /// Each inheriting relation after the one table it leaves, ascending;
    /// `None` where no schema has said.
    leaving: Vec<(Option<TableId>, RelationKind)>,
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
            abilities: AbilityTable::default(),
            inheriting: Vec::new(),
            leaving: Vec::new(),
            conflicts: Vec::new(),
            paths: Vec::new(),
            traversal_budget: DEFAULT_TRAVERSAL_BUDGET,
        }
    }

    /// Declares the domain abilities of `abilities` too, so decisions under
    /// the policy can hold them. Declarations accumulate; at most
    /// [`Rights::DOMAIN_CAPACITY`] are declared in all.
    ///
    /// # Panics
    ///
    /// When the declarations together exceed
    /// [`Rights::DOMAIN_CAPACITY`]; program assembly refuses such a program
    /// first.
    #[must_use]
    pub fn with_abilities(mut self, abilities: Rights) -> Self {
        self.abilities = self.abilities.declare(abilities);
        self
    }

    /// Every declared domain ability.
    pub fn abilities(&self) -> Rights {
        self.abilities.rights()
    }

    pub(crate) fn table(&self) -> &AbilityTable {
        &self.abilities
    }

    /// Grants on an entity also cover entities that point at it through
    /// `relation`, transitively.
    #[must_use]
    pub fn inherit_through(mut self, relation: RelationKind) -> Self {
        if let Err(at) = self.inheriting.binary_search(&relation) {
            self.inheriting.insert(at, relation);
            let unknown = (None, relation);
            let at = self.leaving.partition_point(|known| *known < unknown);
            self.leaving.insert(at, unknown);
        }
        self
    }

    /// States the one table each inheriting relation leaves, as `source`
    /// knows it, so that a walk asks an entity only for the relations it
    /// can have. The schema that answers must refuse an edge from any other
    /// table: such an edge conveys nothing.
    #[must_use]
    pub fn leaving(mut self, source: impl Fn(RelationKind) -> Option<TableId>) -> Self {
        for (table, relation) in &mut self.leaving {
            *table = source(*relation);
        }
        self.leaving.sort_unstable();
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

    /// The inheriting relations an entity of `table` can point through.
    pub(super) fn inheriting_from(
        &self,
        table: TableId,
    ) -> impl Iterator<Item = RelationKind> + '_ {
        [None, Some(table)].into_iter().flat_map(move |source| {
            let first = self.leaving.partition_point(|&(from, _)| from < source);
            let rest = self.leaving.get(first..).unwrap_or_default().iter();
            rest.take_while(move |&&(from, _)| from == source)
                .map(|&(_, relation)| relation)
        })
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

    /// Every declared ability some path rule can deny or some
    /// conflict-of-interest rule can withhold.
    pub(super) fn withholdable(&self) -> Mask {
        let denied = (self.paths.iter()).filter_map(|rule| match rule.effect() {
            PathEffect::Deny(denied) => Some(denied),
            PathEffect::Allow(_) => None,
        });
        let withheld = self.conflicts.iter().map(|&(_, withheld)| withheld);
        denied
            .chain(withheld)
            .fold(Mask::default(), |mask, rights| {
                mask.union(self.abilities.mask(&rights))
            })
    }

    pub fn traversal_budget(&self) -> usize {
        self.traversal_budget
    }
}
