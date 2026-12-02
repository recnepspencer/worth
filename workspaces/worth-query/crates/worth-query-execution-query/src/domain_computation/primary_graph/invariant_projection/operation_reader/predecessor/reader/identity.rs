//! Historical read handles cannot pass as a current mutation projection identity.
use super::*;
use crate::domain_computation::primary_graph::{BeforeBasis, ObservedEntity};
use worth_query_execution_lineage::facade::ports::FragmentObservedEntityInternalPort as _;

/// A historical entity is descriptive read data, never a current mutation handle.
/// The current counterpart is accepted by the ordinary reader:
///
/// Historical identities cannot take that path:
pub struct BeforeEntity<S, E> {
    pub(crate) identity: WorthQueryInvariantEntityIdentity<S, E>,
}
impl<S, E> BeforeEntity<S, E> {
    /// Descriptive full-generation coordinate. Reusing it at C requires fresh
    /// current liveness and declared-read checks through the current reader.
    pub fn entity_id(&self) -> worth_relational::facade::identity::EntityId {
        self.identity.entity_id()
    }
    /// The same handle for a [`BeforeDecisionReader::fragment`] view, which is
    /// the only view that reads it.
    pub fn for_fragment(&self) -> ObservedEntity<E, BeforeBasis> {
        self.identity.observed_at()
    }
}
impl<S, E> Clone for BeforeEntity<S, E> {
    fn clone(&self) -> Self {
        Self {
            identity: self.identity.clone(),
        }
    }
}
impl<S, E> PartialEq for BeforeEntity<S, E> {
    fn eq(&self, other: &Self) -> bool {
        self.identity == other.identity
    }
}
impl<S, E> Eq for BeforeEntity<S, E> {}
impl<S, E> std::fmt::Debug for BeforeEntity<S, E> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("BeforeEntity")
            .field(&self.identity)
            .finish()
    }
}
pub struct BeforeRelation<S, R, F, T> {
    from: BeforeEntity<S, F>,
    to: BeforeEntity<S, T>,
    relation: worth_relational::facade::identity::RelationId,
    marker: PhantomData<fn() -> R>,
}
impl<S, R, F, T> BeforeRelation<S, R, F, T> {
    pub fn from_read(relation: WorthQueryInvariantRelation<S, R, F, T>) -> Self {
        use worth_query_execution_lineage::facade::ports::InvariantRelationInternalPort as _;
        let (relation_id, from, to) = relation.into_parts();
        Self {
            from: BeforeEntity { identity: from },
            to: BeforeEntity { identity: to },
            relation: relation_id,
            marker: PhantomData,
        }
    }
    pub fn from(&self) -> &BeforeEntity<S, F> {
        &self.from
    }
    pub fn to(&self) -> &BeforeEntity<S, T> {
        &self.to
    }
    pub fn into_from(self) -> BeforeEntity<S, F> {
        self.from
    }
    pub fn into_to(self) -> BeforeEntity<S, T> {
        self.to
    }
    pub fn relation_id(&self) -> worth_relational::facade::identity::RelationId {
        self.relation
    }
}
