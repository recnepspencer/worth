//! Relations: typed edges between entities and the graph laws they obey.

use worth_authz::{RebacPolicy, RelationKind, Rights};
use worth_value::{DeleteRule, GraphLaw, SchemaDescriptor};

use super::entity::WorthEntity;
use crate::row::{lower, FieldDecl, WorthRow};
use crate::Error;

const fn declares(seen: u16, law: GraphLaw) -> bool {
    seen & (1 << law.ordinal()) != 0
}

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
    valid_from: Option<u16>,
    expires_at: Option<u16>,
    identity: Option<&'static [FieldDecl]>,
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
            valid_from: None,
            expires_at: None,
            identity: None,
        }
    }

    /// Mints a [`crate::RelationId`] per edge: each edge is a row of its
    /// own whose fields are `identity`, the two endpoints `from` and `to`
    /// followed by the payload fields ([`RelationDecl::identity`]), so a
    /// rewire and a payload edit touch different fields and merge apart.
    pub const fn identifiable(self, identity: &'static [FieldDecl]) -> Self {
        assert!(
            identity.len() == self.fields.len() + 2,
            "an identified edge's fields are its two endpoints and its payload; declare `fields` first"
        );
        Self {
            identity: Some(identity),
            ..self
        }
    }

    /// The fields of an identified edge: `endpoints` then `payload`.
    pub const fn identity<const N: usize>(
        endpoints: [FieldDecl; 2],
        payload: &[FieldDecl],
    ) -> [FieldDecl; N] {
        assert!(N == payload.len() + 2, "two endpoints and the payload");
        let [from, to] = endpoints;
        let mut fields = [from; N];
        let (mut slots, mut rest): (&mut [FieldDecl], _) = (&mut fields, payload);
        let mut written = 0_usize;
        while let [slot, tail @ ..] = slots {
            *slot = match (written, rest.split_first()) {
                (0, _) => from,
                (1, _) => to,
                (_, Some((field, more))) => {
                    rest = more;
                    *field
                }
                // The assertion above leaves no slot past the payload.
                (_, None) => from,
            };
            written += 1;
            slots = tail;
        }
        fields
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

    /// Edges hold only from the `Timestamp` payload field at `valid_from`
    /// and before the one at `expires_at`; either may be absent.
    pub const fn validity(self, valid_from: Option<u16>, expires_at: Option<u16>) -> Self {
        Self {
            valid_from,
            expires_at,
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
                || !(declares(seen, GraphLaw::Acyclic)
                    || declares(seen, GraphLaw::Symmetric)
                    || declares(seen, GraphLaw::Orbit)),
            "acyclic, symmetric and orbit laws need `from` and `to` to be the same entity"
        );
        assert!(
            !(declares(seen, GraphLaw::Acyclic)
                && (declares(seen, GraphLaw::Symmetric) || declares(seen, GraphLaw::Orbit))),
            "an acyclic relation cannot be symmetric or form orbits: both imply cycles"
        );
        assert!(
            !(declares(seen, GraphLaw::Orbit)
                && declares(
                    seen,
                    GraphLaw::Cardinality {
                        max_out: None,
                        max_in: None
                    }
                )),
            "an orbit already fixes one outgoing and one incoming edge; drop max_out / max_in"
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

    /// The fields of each identified edge (endpoints, then payload), when
    /// the relation is identifiable.
    pub const fn identity_fields(&self) -> Option<&'static [FieldDecl]> {
        self.identity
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

    /// The payload positions of the validity window `(valid_from,
    /// expires_at)`.
    pub const fn validity_fields(&self) -> (Option<u16>, Option<u16>) {
        (self.valid_from, self.expires_at)
    }

    /// `policy` with this relation's conflict-of-interest rule, if any.
    pub fn govern(&self, policy: RebacPolicy) -> RebacPolicy {
        if self.deny.is_empty() {
            return policy;
        }
        policy.deny_on_relation(self.kind(), self.deny)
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
                | GraphLaw::Orbit
                | GraphLaw::OrbitLimit(_)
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

/// A relation from [`WorthRelation::From`] rows to [`WorthRelation::To`] rows.
// v2-guard: law-trait
pub trait WorthRelation: WorthRow {
    type From: WorthEntity;
    type To: WorthEntity;
    const RELATION: RelationDecl;
}

/// A relation whose every edge is a row of its own with a
/// [`crate::RelationId`]: rewired in place, its payload edited field by
/// field.
#[diagnostic::on_unimplemented(
    message = "relation `{Self}` is not identifiable: its edges have no id to rewire or edit",
    label = "this relation's edges are keyed by their endpoints alone",
    note = "declare `#[worth(relation = .., identifiable)]` to mint a RelationId for each edge"
)]
// v2-guard: law-trait
pub trait IdentifiableRelation: WorthRelation {}
