//! Relations: typed edges between entities and the graph laws they obey.

use std::any::TypeId;
use worth_authz::{Ability, RebacPolicy, RelationKind, Rights};
use worth_value::{DeleteRule, GraphLaw, SchemaDescriptor};

use super::entity::WorthEntity;
use crate::row::{lower, FieldDecl, WorthRow};
use crate::Error;

const fn declares(seen: u16, law: GraphLaw) -> bool {
    seen & (1 << law.ordinal()) != 0
}

// Resolve lazily. An endpoint's fields can themselves link to this relation.
#[derive(Clone, Copy, Debug)]
struct RelationType {
    id: TypeId,
    resolve: fn() -> (
        &'static RelationDecl,
        &'static super::EntityDecl,
        &'static super::EntityDecl,
    ),
}

impl PartialEq for RelationType {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl Eq for RelationType {}

/// The declaration of one relation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RelationDecl {
    name: &'static str,
    version: u16,
    from: &'static str,
    to: &'static str,
    laws: &'static [GraphLaw],
    fields: &'static [FieldDecl],
    deny: Rights,
    identified: bool,
    target_ability: Option<Ability>,
    typed: Option<RelationType>,
}

impl RelationDecl {
    pub const fn new(
        name: &'static str,
        version: u16,
        from: &'static str,
        to: &'static str,
    ) -> Self {
        Self {
            name,
            version,
            from,
            to,
            laws: &[],
            fields: &[],
            deny: Rights::NONE,
            identified: false,
            target_ability: None,
            typed: None,
        }
    }

    #[doc(hidden)]
    pub const fn typed<R: WorthRelation>(self) -> Self {
        Self {
            typed: Some(RelationType {
                id: TypeId::of::<R>(),
                resolve: || (&R::RELATION, &R::From::ENTITY, &R::To::ENTITY),
            }),
            ..self
        }
    }

    /// Mints a [`crate::handles::RelationId`] per edge: each edge is a row of its
    /// own, holding its two endpoints in one aspect and each payload field
    /// in its own, so a rewire and a payload edit merge apart while two
    /// concurrent rewires conflict. The edge follows its row.
    pub const fn identifiable(self) -> Self {
        Self {
            identified: true,
            ..self
        }
    }

    /// Relating an edge needs `ability` on its target instead of write
    /// (write on its source still): a part catalog's readers may link to
    /// a part they may not edit. Relating also needs the target in sight,
    /// so a target the writer may not read answers as absent.
    pub const fn requires_on_target(self, ability: Ability) -> Self {
        Self {
            target_ability: Some(ability),
            ..self
        }
    }

    /// The ability relating needs on the target in place of write, if any.
    pub const fn target_ability(&self) -> Option<Ability> {
        self.target_ability
    }

    /// A conflict-of-interest rule: `rights` are withheld on a `from` row
    /// whose edge points at the reading principal (or one of its groups),
    /// dominating every grant, such as an author reviewing their own paper.
    pub const fn deny_on_relation(self, rights: Rights) -> Self {
        Self {
            deny: rights,
            ..self
        }
    }

    /// Declares `laws`, refusing at compile time (in a constant) a repeated
    /// law and laws that contradict each other or the endpoints.
    pub const fn laws(self, laws: &'static [GraphLaw]) -> Self {
        let mut seen = 0u16;
        let mut unchecked = laws;
        while let [law, rest @ ..] = unchecked {
            let bit = 1u16 << law.ordinal();
            assert!(
                seen & bit == 0,
                "a relation declares the same graph law twice"
            );
            seen |= bit;
            unchecked = rest;
        }
        let homogeneous = crate::names::same_name(self.from, self.to);
        assert!(
            homogeneous
                || !(declares(seen, GraphLaw::Acyclic) || declares(seen, GraphLaw::Symmetric)),
            "acyclic and symmetric laws require the same entity at both ends"
        );
        assert!(
            !(declares(seen, GraphLaw::Acyclic) && declares(seen, GraphLaw::Symmetric)),
            "a symmetric relation cannot be acyclic"
        );
        Self { laws, ..self }
    }

    pub const fn fields(self, fields: &'static [FieldDecl]) -> Self {
        Self { fields, ..self }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn from(&self) -> &'static str {
        self.from
    }

    pub const fn to(&self) -> &'static str {
        self.to
    }

    pub const fn graph_laws(&self) -> &'static [GraphLaw] {
        self.laws
    }

    pub const fn field_decls(&self) -> &'static [FieldDecl] {
        self.fields
    }

    /// Whether each edge is a row of its own with a [`crate::handles::RelationId`].
    pub const fn is_identifiable(&self) -> bool {
        self.identified
    }

    /// The table an identifiable relation's edge rows live in, derived from
    /// the persisted name.
    pub fn table(&self) -> worth_id::TableId {
        worth_id::TableId::derive(self.name)
    }

    /// The relationship kind authorization records edges of this relation
    /// under, derived from the persisted name.
    pub fn kind(&self) -> RelationKind {
        RelationKind::new(self.table().get())
    }

    /// The abilities a conflict-of-interest rule withholds; empty when none.
    pub const fn denied_rights(&self) -> Rights {
        self.deny
    }

    /// `policy` with this relation's conflict-of-interest rule, if any.
    pub fn govern(&self, policy: RebacPolicy) -> RebacPolicy {
        if self.deny.is_empty() {
            return policy;
        }
        policy.deny_on_relation(self.kind(), self.deny)
    }

    pub fn matches_endpoints<R: WorthRelation>(&self) -> bool {
        self.binding() == Some((TypeId::of::<R>(), &R::From::ENTITY, &R::To::ENTITY))
    }

    pub(crate) fn binding(
        &self,
    ) -> Option<(
        TypeId,
        &'static super::EntityDecl,
        &'static super::EntityDecl,
    )> {
        let ty = self.typed?;
        let (decl, from, to) = (ty.resolve)();
        (decl == self && self.from == from.name() && self.to == to.name())
            .then_some((ty.id, from, to))
    }

    /// Whether each source row has at most one plain edge out.
    pub(crate) fn single_target(&self) -> bool {
        self.plain(|max_out, _| max_out == Some(1))
    }

    /// Whether each target row has at most one plain edge in.
    pub(crate) fn single_source(&self) -> bool {
        self.plain(|_, max_in| max_in == Some(1))
    }

    /// Directed edges with no payload or id of their own, whose limits
    /// satisfy `limits`.
    fn plain(&self, limits: impl Fn(Option<u64>, Option<u64>) -> bool) -> bool {
        !self.identified
            && !self.has(GraphLaw::Symmetric)
            && self.fields.is_empty()
            && self.laws.iter().any(|law| {
                matches!(law, GraphLaw::Cardinality { max_out, max_in } if limits(*max_out, *max_in))
            })
    }

    /// Whether exactly `law`, payload included, is declared.
    pub fn has(&self, law: GraphLaw) -> bool {
        self.laws.contains(&law)
    }

    /// The declared delete rule, `Block` when none is declared.
    pub fn on_delete(&self) -> DeleteRule {
        self.laws
            .iter()
            .find_map(|law| match law {
                GraphLaw::OnDelete(rule) => Some(*rule),
                GraphLaw::Cardinality { .. }
                | GraphLaw::Acyclic
                | GraphLaw::NoSelfEdge
                | GraphLaw::UniqueEdge
                | GraphLaw::CrossContext
                | GraphLaw::Symmetric
                | GraphLaw::SamePartition
                | GraphLaw::MinReachability(_)
                | GraphLaw::ReachableFrom(_)
                | GraphLaw::Owned => None,
            })
            .unwrap_or(DeleteRule::Block)
    }

    /// The schema of the edge payload.
    pub fn schema(&self) -> Result<SchemaDescriptor, Error> {
        lower(self.name, self.version, self.fields)
    }
}

impl FieldDecl {
    pub const fn link<R: WorthRelation>(self) -> Self {
        self.classified(crate::row::Posture::Link(
            R::ROW_NAME,
            TypeId::of::<R>(),
            TypeId::of::<R::To>(),
        ))
    }
}

/// A relation from [`WorthRelation::From`] rows to [`WorthRelation::To`] rows.
// v2-guard: law-trait
pub trait WorthRelation: WorthRow {
    const EDITS: &'static [crate::decl::ActionDecl] = &[];
    type From: WorthEntity;
    type To: WorthEntity;
    const RELATION: RelationDecl;
}

/// A relation whose every edge is a row of its own with a
/// [`crate::handles::RelationId`]: rewired in place, its payload edited field by
/// field.
#[diagnostic::on_unimplemented(
    message = "relation `{Self}` is not identifiable: its edges have no id to rewire or edit",
    label = "this relation's edges are keyed by their endpoints alone",
    note = "add `identifiable` to the `#[worth(name = ..., from = ..., to = ...)]` attribute to mint a RelationId for each edge"
)]
// v2-guard: law-trait
pub trait IdentifiableRelation: WorthRelation {}

/// A ranked table whose order is maintained within each owner. Each
/// directed edge in any of the listed relations runs from earlier to later.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TopologicalRank {
    field: crate::row::FieldId,
    owner: &'static RelationDecl,
    edges: &'static [RelationDecl],
}

impl TopologicalRank {
    /// The owner relation runs from the ranked row to its disclosure owner.
    pub const fn new<T: WorthEntity, F>(
        field: crate::row::FieldRef<T, u64, F>,
        owner: &'static RelationDecl,
        edges: &'static [RelationDecl],
    ) -> Self {
        Self {
            field: field.id(),
            owner,
            edges,
        }
    }

    pub const fn rank_field(&self) -> crate::row::FieldId {
        self.field
    }

    pub const fn owner(&self) -> &'static RelationDecl {
        self.owner
    }

    pub const fn edges(&self) -> &'static [RelationDecl] {
        self.edges
    }
}

/// A bounded walk in the union of one owner's precedence relations.
// v2-guard: law-trait
pub trait WorthReach: 'static {
    type Over: WorthEntity;
    const REACH: ReachDecl;
}

/// The exact operator installed by a program's `reaches` list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReachDecl {
    id: TypeId,
    name: &'static str,
    over: &'static super::EntityDecl,
    along: &'static [RelationDecl],
    limits: (usize, usize, usize),
}

impl ReachDecl {
    pub const fn new<R: WorthReach>(
        name: &'static str,
        along: &'static [RelationDecl],
        depth: usize,
        rows: usize,
        edges: usize,
    ) -> Self {
        assert!(rows > 0, "a reach must admit its root");
        Self {
            id: TypeId::of::<R>(),
            name,
            over: &R::Over::ENTITY,
            along,
            limits: (depth, rows, edges),
        }
    }

    pub const fn name(self) -> &'static str {
        self.name
    }
    pub const fn over(self) -> super::EntityDecl {
        *self.over
    }
    pub const fn along(self) -> &'static [RelationDecl] {
        self.along
    }
    pub const fn limits(self) -> (usize, usize, usize) {
        self.limits
    }
    pub fn matches<R: WorthReach>(self) -> bool {
        self.id == TypeId::of::<R>() && self.over() == R::Over::ENTITY
    }
}
