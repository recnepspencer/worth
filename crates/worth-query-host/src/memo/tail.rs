//! What a memoized output depends on beyond its own direct footprint.

/// A registered predicate. All pages of one call share its operands.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Probe {
    Spatial(&'static str),
    Query(&'static str),
    /// The settled pairs of one end, by their producer.
    Pairs(&'static str),
}

/// Owned footprint descriptions survive eviction of every child entry.
#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum MemoField {
    /// A row some settled row in the answer was computed from. It must stay
    /// readable wherever it moves, which no posture tells. First, so the
    /// rows a stored `Reading` ends with are never followed by an entity.
    Witness {
        entity: worth_id::EntityId,
        scope: worth_id::ScopeKey,
        /// The rights used, as [`worth_authz::Rights::stored`] has them.
        needed: (u64, Vec<u64>),
    },
    Reading {
        producer: &'static str,
        relation: Option<&'static str>,
        rows: Option<Vec<worth_id::EntityId>>,
    },
    Incident {
        relation: &'static str,
        owner: worth_id::EntityId,
        incoming: bool,
        limit: usize,
    },
    Batch {
        relation: &'static str,
        sources: Vec<worth_id::EntityId>,
        incoming: bool,
        limit: usize,
        target: worth_id::TableId,
        projected: std::collections::BTreeSet<worth_id::SchemaAspectId>,
        targets: Vec<worth_id::EntityId>,
    },
    Resolution(
        worth_value::PersistentNameId,
        worth_relational::ResolutionSelection,
    ),
    HeldName(worth_id::EntityId),
    Output(&'static str, worth_id::EntityId),
    Predicate(Probe, Vec<u8>),
}
