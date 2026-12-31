//! Typed field history and snapshot differences.

use worth_query_decl::lowering::{Declares, Entity, FieldRef, FieldType, WorthEntity};
use worth_query_decl::EntityRef;
use worth_relational::FieldMerge;

use super::PinnedSnapshot;
use crate::{Error, FieldRevision};

impl<P> PinnedSnapshot<P> {
    /// Up to `limit` visible revisions of this field, newest first.
    #[inline]
    pub fn why_changed<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        limit: usize,
    ) -> Result<Vec<FieldRevision<T>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.pinned()?.revisions(entity.id(), field.id(), limit)
    }

    /// This commit's merge decision for a disclosed field, if any.
    #[inline]
    pub fn why_merged<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<FieldMerge>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.pinned()?.field_merge(entity.id(), field.id())
    }
}
