//! Disclosed batches on the settled head.

use worth_id::ScopeKey;
use worth_query_decl::{
    Declares, Entity, EntityRef, Relation, WorthEntity, WorthProjection, WorthRelation,
};

use super::{DisclosedEntity, PreviewSnapshot};
use crate::{Error, NeighborBatch};

impl<P> PreviewSnapshot<'_, P> {
    /// As [`PinnedSnapshot::neighbors_many`](crate::PinnedSnapshot::neighbors_many).
    pub fn neighbors_many<R, M>(
        &self,
        sources: &[EntityRef<R::From>],
        rows: usize,
    ) -> Result<NeighborBatch<R::From, M>, Error>
    where
        R: WorthRelation,
        M: WorthProjection<Of = R::To>,
        P: Declares<Relation, R>,
    {
        self.settled.neighbors_many::<R, M>(sources, rows)
    }

    /// As [`PinnedSnapshot::neighbors_in_many`](crate::PinnedSnapshot::neighbors_in_many).
    pub fn neighbors_in_many<R, M>(
        &self,
        sources: &[EntityRef<R::To>],
        rows: usize,
    ) -> Result<NeighborBatch<R::To, M>, Error>
    where
        R: WorthRelation,
        M: WorthProjection<Of = R::From>,
        P: Declares<Relation, R>,
    {
        self.settled.neighbors_in_many::<R, M>(sources, rows)
    }

    /// As [`PinnedSnapshot::partition`](crate::PinnedSnapshot::partition).
    pub fn partition<E: WorthEntity>(
        &self,
        scope: ScopeKey,
    ) -> Result<Vec<DisclosedEntity<E>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.settled.partition(scope)
    }
}
