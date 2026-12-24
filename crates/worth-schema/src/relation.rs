//! Relation declarations and the native graph laws each one opts into,
//! named in the one shared vocabulary ([`GraphLaw`]) a declaration lowers
//! into unchanged.

use std::collections::BTreeMap;

use worth_authz::{Ability, FieldPolicy};
use worth_id::{SchemaAspectId, TableId};
use worth_value::{DeleteRule, GraphLaw};

use super::AspectDecl;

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
    pub(crate) orbit: bool,
    pub(crate) orbit_limit: Option<u64>,
    pub(crate) same_partition: bool,
    pub(crate) owned: bool,
    pub(crate) reach_from: Option<TableId>,
    pub(crate) min_in: Option<u64>,
    /// An identified relation's endpoints aspect: each edge follows the
    /// row holding it.
    pub(crate) identified: Option<SchemaAspectId>,
    /// Source aspect storing the sole target and whether it may be empty.
    linked: Option<(SchemaAspectId, bool)>,
    /// The ability relating to or from a target needs on the target in
    /// place of write; `None` needs write on both ends.
    pub(crate) target_ability: Option<Ability>,
}

impl RelationDecl {
    pub fn required_target_ability(&self) -> Option<Ability> {
        self.target_ability
    }

    /// A relation declaring no law: self-edges allowed, both endpoints in
    /// one disclosure scope, and a delete of a target refused while edges
    /// point at it ([`DeleteRule::Block`]).
    pub fn new(kind: u32, from: TableId, to: TableId) -> Self {
        Self {
            kind,
            from,
            to,
            max_out: None,
            max_in: None,
            acyclic: false,
            self_edges: true,
            on_delete: DeleteRule::Block,
            cross_context: false,
            symmetric: false,
            orbit: false,
            orbit_limit: None,
            same_partition: false,
            owned: false,
            reach_from: None,
            min_in: None,
            linked: None,
            identified: None,
            target_ability: None,
        }
    }

    /// Declares every law of `laws`, in order.
    #[must_use]
    pub fn laws(self, laws: &[GraphLaw]) -> Self {
        laws.iter().fold(self, |decl, law| decl.law(*law))
    }

    /// Declares `law`.
    #[must_use]
    pub fn law(mut self, law: GraphLaw) -> Self {
        match law {
            GraphLaw::Cardinality { max_out, max_in } => {
                (self.max_out, self.max_in) = (max_out, max_in)
            }
            GraphLaw::Acyclic => self.acyclic = true,
            GraphLaw::NoSelfEdge => self.self_edges = false,
            // An edge is keyed by its endpoints and kind: at most one per
            // `(from, to)` holds without a declaration.
            GraphLaw::UniqueEdge => {}
            GraphLaw::OnDelete(rule) => self.on_delete = rule,
            GraphLaw::CrossContext => self.cross_context = true,
            GraphLaw::Symmetric => self.symmetric = true,
            GraphLaw::Orbit => self.orbit = true,
            GraphLaw::OrbitLimit(limit) => self.orbit_limit = Some(limit),
            GraphLaw::SamePartition => self.same_partition = true,
            GraphLaw::MinReachability(minimum) => self.min_in = Some(minimum),
            GraphLaw::ReachableFrom(root) => self.reach_from = Some(root),
            GraphLaw::Owned => (self.owned, self.on_delete) = (true, DeleteRule::Block),
        }
        self
    }

    /// The source field and the outgoing edge must agree at every admission.
    #[must_use]
    pub fn linked_by(mut self, field: SchemaAspectId, optional: bool) -> Self {
        self.linked = Some((field, optional));
        self
    }

    pub fn linked_field(&self) -> Option<(SchemaAspectId, bool)> {
        self.linked
    }

    /// Gives each edge an id: the edge is the row holding it in
    /// `endpoints`, a two-field three-way aspect `[from, to]`, so concurrent
    /// rewires conflict. Its half edges follow that row as each commit
    /// seals, put, moved and removed with it, and are never related or
    /// unrelated directly; two rows holding one pair of endpoints are
    /// refused, and deleting an endpoint deletes the rows of its edges.
    #[must_use]
    pub fn identified_by(mut self, endpoints: SchemaAspectId) -> Self {
        self.identified = Some(endpoints);
        self
    }

    /// Relating an edge needs `ability` on its target instead of write:
    /// the source half is the writer's own row, the target half is a link
    /// the target's holders allow. A half removed with a deleted endpoint
    /// is that endpoint's cleanup and needs nothing of the other.
    #[must_use]
    pub fn target_ability(mut self, ability: Ability) -> Self {
        self.target_ability = Some(ability);
        self
    }

    pub fn from(&self) -> TableId {
        self.from
    }

    pub fn to(&self) -> TableId {
        self.to
    }

    pub fn max_out(&self) -> Option<u64> {
        self.max_out
    }

    pub fn max_in(&self) -> Option<u64> {
        self.max_in
    }

    pub fn acyclic(&self) -> bool {
        self.acyclic
    }

    pub fn self_edges(&self) -> bool {
        self.self_edges
    }

    pub fn on_delete(&self) -> DeleteRule {
        self.on_delete
    }

    pub fn cross_context(&self) -> bool {
        self.cross_context
    }

    pub fn symmetric(&self) -> bool {
        self.symmetric
    }

    pub fn orbit(&self) -> bool {
        self.orbit
    }

    pub fn orbit_limit(&self) -> Option<u64> {
        self.orbit_limit
    }

    pub fn same_partition(&self) -> bool {
        self.same_partition
    }

    pub fn owned(&self) -> bool {
        self.owned
    }

    pub fn reach_from(&self) -> Option<TableId> {
        self.reach_from
    }

    pub fn min_in(&self) -> Option<u64> {
        self.min_in
    }

    pub fn identified(&self) -> Option<SchemaAspectId> {
        self.identified
    }

    /// Whether each edge is a directed fact of its source row, seen by
    /// whoever sees that row: it has no row of its own, and any field of
    /// the source that stores its target is open.
    pub fn disclosed_with_source(&self, aspects: &BTreeMap<SchemaAspectId, AspectDecl>) -> bool {
        self.identified.is_none()
            && !self.symmetric
            && self.linked.is_none_or(|(field, _)| {
                (aspects.get(&field)).is_some_and(|a| a.policies() == [FieldPolicy::Open])
            })
    }

    pub fn kind(&self) -> u32 {
        self.kind
    }
}

/// Which way a walk, or an invariant reading along a relation, follows
/// the relation's edges.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum WalkDirection {
    /// From an edge's source to its target.
    Out,
    /// From an edge's target to its source.
    In,
    /// Both ways.
    Both,
}
