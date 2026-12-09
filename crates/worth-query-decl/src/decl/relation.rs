//! Relations: typed edges between entities and the graph laws they obey.

use worth_authz::{RebacPolicy, RelationKind, Rights};
use worth_value::SchemaDescriptor;

use super::entity::WorthEntity;
use crate::names::table_of;
use crate::row::{lower, FieldDecl, WorthRow};
use crate::Error;

/// What deleting an endpoint does to its edges.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DeleteRule {
    /// Refuse the delete while edges remain.
    Block,
    /// Delete the edges with the endpoint.
    Cascade,
}

/// One of the ten native graph integrity laws a relation may declare.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GraphLaw {
    /// At most this many outgoing / incoming edges per endpoint.
    Cardinality {
        max_out: Option<u32>,
        max_in: Option<u32>,
    },
    /// No directed cycle.
    Acyclic,
    /// No edge from a row to itself.
    NoSelfEdge,
    /// At most one edge per `(from, to)`, phantom-guarded under MVCC.
    UniqueEdge,
    /// The delete rule for endpoints (`Block` when undeclared).
    OnDelete(DeleteRule),
    /// Endpoints may live in different row scopes (a branch row pointing at
    /// a home record); without it both endpoints share a scope.
    CrossContext,
    /// Every edge `a -> b` has its mirror `b -> a`.
    Symmetric,
    /// Every row has exactly one outgoing and one incoming edge, so the
    /// relation partitions rows into closed orbits.
    Orbit,
    /// Both endpoints share one disclosure scope.
    SamePartition,
    /// Every target keeps at least this many incoming edges.
    MinReachability(u32),
}

const fn declares(seen: u16, law: GraphLaw) -> bool {
    seen & (1 << law.ordinal()) != 0
}

impl GraphLaw {
    const fn ordinal(self) -> u8 {
        match self {
            Self::Cardinality { .. } => 0,
            Self::Acyclic => 1,
            Self::NoSelfEdge => 2,
            Self::UniqueEdge => 3,
            Self::OnDelete(_) => 4,
            Self::CrossContext => 5,
            Self::Symmetric => 6,
            Self::Orbit => 7,
            Self::SamePartition => 8,
            Self::MinReachability(_) => 9,
        }
    }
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
        }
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

    /// The relationship kind authorization records edges of this relation
    /// under, derived from the persisted name.
    pub const fn kind(&self) -> RelationKind {
        RelationKind::new(table_of(self.name).get())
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
                | GraphLaw::SamePartition
                | GraphLaw::MinReachability(_) => None,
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
