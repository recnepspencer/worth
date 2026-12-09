//! Which relations carry rights, which relations withhold them, and how
//! much traversal one decision may do.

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
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RebacPolicy {
    inheriting: Vec<RelationKind>,
    conflicts: Vec<(RelationKind, Rights)>,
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

    /// Every ability some conflict-of-interest rule can withhold.
    pub(crate) fn conflictable(&self) -> Rights {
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
