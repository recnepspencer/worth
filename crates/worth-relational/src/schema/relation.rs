//! Relation declarations and the native graph laws each one opts into.

use worth_id::TableId;

/// What deleting an entity does to the edges that touch it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeleteRule {
    /// Refuse while the entity is a target of this relation.
    Block,
    /// Delete the sources pointing at it too, recursively.
    Cascade,
    /// Drop the edges and keep both entities.
    Detach,
}

/// One directed relation from entities of `from` to entities of `to`.
#[derive(Clone, Debug)]
pub struct RelationDecl {
    pub(crate) kind: u32,
    pub(crate) from: TableId,
    pub(crate) to: TableId,
    pub(crate) max_out: Option<u64>,
    pub(crate) max_in: Option<u64>,
    pub(crate) acyclic: bool,
    pub(crate) self_edges: bool,
    pub(crate) on_delete: DeleteRule,
    pub(crate) cross_context: bool,
    pub(crate) symmetric: bool,
    pub(crate) orbit_limit: Option<u64>,
    pub(crate) same_partition: bool,
    pub(crate) owned: bool,
    pub(crate) reach_from: Option<TableId>,
    pub(crate) min_in: Option<u64>,
}

impl RelationDecl {
    /// A relation with every law off except: no self-edges, no crossing of
    /// disclosure contexts, and detaching deletes.
    pub fn new(kind: u32, from: TableId, to: TableId) -> Self {
        Self {
            kind,
            from,
            to,
            max_out: None,
            max_in: None,
            acyclic: false,
            self_edges: false,
            on_delete: DeleteRule::Detach,
            cross_context: false,
            symmetric: false,
            orbit_limit: None,
            same_partition: false,
            owned: false,
            reach_from: None,
            min_in: None,
        }
    }

    /// At most `out` edges leave a source and `into` arrive at a target.
    pub fn cardinality(mut self, out: Option<u64>, into: Option<u64>) -> Self {
        self.max_out = out;
        self.max_in = into;
        self
    }

    pub fn acyclic(mut self) -> Self {
        self.acyclic = true;
        self
    }

    pub fn allow_self_edges(mut self) -> Self {
        self.self_edges = true;
        self
    }

    pub fn on_delete(mut self, rule: DeleteRule) -> Self {
        self.on_delete = rule;
        self
    }

    /// Lets an edge join entities of different disclosure scopes.
    pub fn allow_cross_context(mut self) -> Self {
        self.cross_context = true;
        self
    }

    /// Every edge has its reverse; writing one writes both.
    pub fn symmetric(mut self) -> Self {
        self.symmetric = true;
        self
    }

    /// The connected components of this relation (its orbits) hold at most `limit` entities.
    pub fn orbit_limit(mut self, limit: u64) -> Self {
        self.orbit_limit = Some(limit);
        self
    }

    /// Both endpoints must live in the same cluster.
    pub fn same_partition(mut self) -> Self {
        self.same_partition = true;
        self
    }

    /// The source owns the target: deleting the source deletes its owned
    /// children, recursively, in the same commit.
    pub fn owned(mut self) -> Self {
        self.owned = true;
        self.on_delete = DeleteRule::Block;
        self
    }

    /// Every target must stay reachable, through this relation, from an
    /// entity of `root`.
    pub fn reachable_from(mut self, root: TableId) -> Self {
        self.reach_from = Some(root);
        self
    }

    /// Every live target keeps at least `minimum` incoming edges of this
    /// relation, from the batch that creates it on.
    pub fn min_in_degree(mut self, minimum: u64) -> Self {
        self.min_in = Some(minimum);
        self
    }

    pub fn kind(&self) -> u32 {
        self.kind
    }
}
