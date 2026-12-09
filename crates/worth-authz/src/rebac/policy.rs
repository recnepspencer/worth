//! Which relations carry rights, and how much traversal one decision may do.

use crate::facts::RelationKind;

/// The default bound on entities one traversal may expand.
pub const DEFAULT_TRAVERSAL_BUDGET: usize = 65_536;

/// How grants flow through the relationship graph.
///
/// Group membership always carries rights from a group to its members,
/// transitively. A grant on an entity also covers every entity that reaches
/// it through the relations named by [`inherit_through`](Self::inherit_through),
/// such as an item inside a granted folder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RebacPolicy {
    inheriting: Vec<RelationKind>,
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

    pub fn traversal_budget(&self) -> usize {
        self.traversal_budget
    }
}
