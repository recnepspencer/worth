//! Typed field history and snapshot differences.

use worth_query_decl::{Declares, Entity, EntityRef, RowField, WorthEntity};
use worth_relational::FieldMerge;

use super::PinnedSnapshot;
use crate::{Error, FieldRevision};

impl<P> PinnedSnapshot<P> {
    /// Up to `limit` visible revisions of this field, newest first.
    #[inline]
    pub fn why_changed<E: WorthEntity, F: RowField<E>>(
        &self,
        entity: EntityRef<E>,
        field: F,
        limit: usize,
    ) -> Result<Vec<FieldRevision<F::Value>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.pinned()?
            .revisions(entity.id(), field.field_id(), limit)
    }

    /// This commit's merge decision for a disclosed field, if any.
    #[inline]
    pub fn why_merged<E: WorthEntity, F: RowField<E>>(
        &self,
        entity: EntityRef<E>,
        field: F,
    ) -> Result<Option<FieldMerge>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.pinned()?.field_merge(entity.id(), field.field_id())
    }
}
