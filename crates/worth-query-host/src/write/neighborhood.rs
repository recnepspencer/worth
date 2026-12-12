//! Disclosed entities over the tracked prefix of one ordered edit.
use worth_authz::DisclosedOptional;
use worth_id::EntityId;
use worth_query_decl::{Declares, EntityRef, WorthEntity, WorthRelation};
use worth_relational::WalkDirection;

use super::EditView;
use crate::{DisclosedEntity, Error, Walk};

impl<P, A> EditView<'_, P, A> {
    /// At most `limit` visible outgoing neighbors, in entity order.
    /// Check [`Walk::truncated`] before treating this as the whole adjacency.
    pub fn neighbors<R: WorthRelation>(
        &mut self,
        from: EntityRef<R::From>,
        limit: usize,
    ) -> Result<Walk<R::To>, Error>
    where
        P: Declares<R>,
    {
        self.adjacent::<R, _>(from.id(), WalkDirection::Out, limit)
    }

    /// Incoming neighbors under the same bound and opening authority.
    pub fn neighbors_in<R: WorthRelation>(
        &mut self,
        to: EntityRef<R::To>,
        limit: usize,
    ) -> Result<Walk<R::From>, Error>
    where
        P: Declares<R>,
    {
        self.adjacent::<R, _>(to.id(), WalkDirection::In, limit)
    }

    fn adjacent<R: WorthRelation, E: WorthEntity>(
        &mut self,
        from: EntityId,
        direction: WalkDirection,
        limit: usize,
    ) -> Result<Walk<E>, Error> {
        let kind = self.fields.core.lowered.relation(R::RELATION.name())?;
        let walked =
            self.fields
                .tx
                .adjacent((kind, direction), from, limit, self.fields.created)?;
        let rows = walked
            .steps()
            .iter()
            .map(|&(_, id)| self.disclosed(id)?.ok_or(Error::NotFound(id)))
            .collect::<Result<Vec<_>, _>>()?;
        Walk::from_rows(walked, rows)
    }

    pub(super) fn disclosed<E: WorthEntity>(
        &mut self,
        id: EntityId,
    ) -> Result<Option<DisclosedEntity<E>>, Error> {
        let fields: Vec<_> = (0..E::FIELDS.len()).collect();
        let Some(values) = self.fields.verdicts((E::ENTITY.table(), id), &fields)? else {
            return Ok(None);
        };
        Ok(Some(DisclosedEntity::new(
            id,
            values
                .into_iter()
                .map(DisclosedOptional::into_field)
                .collect(),
        )))
    }
}
