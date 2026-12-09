//! The one reader of an entity's raw placement in a view's selected rows.
//! Every point lookup there sees only [`DisclosedLookup`]: an entity the
//! audience may see, or `Hidden` — absent and withheld alike — so no
//! caller can answer the two differently and leak an existence oracle.
//! An entity's aspect rows are reachable only through a [`Located`],
//! which only a visible lookup mints. A diff between two commits
//! (`ReadView::diff_from`) is the one exception: it reads each commit's
//! placements itself, and discloses every row it reports through the
//! view's disclosure.

use worth_authz::{DisclosedRow, Disclosure, RowRef, RowShape};
use worth_id::{EntityId, SchemaAspectId};

use super::ReadView;
use crate::constraints::{aspect_key, directory_key};
use crate::rows::{Cell, DirectoryRow, RowKey, Scope};
use crate::Error;

/// What a point lookup shows the audience.
pub(crate) enum DisclosedLookup<T> {
    Visible(T),
    /// Absent, or present and withheld: never which.
    Hidden,
}

/// An entity the audience may see, and where it is placed.
#[derive(Clone, Copy)]
pub(crate) struct Located {
    entity: EntityId,
    placement: DirectoryRow,
}

impl Located {
    pub(crate) fn row(&self) -> RowRef {
        RowRef::new(self.entity, self.placement.scope)
    }

    /// The key of the entity's `aspect` row.
    pub(crate) fn key(&self, aspect: SchemaAspectId) -> RowKey {
        aspect_key(self.placement, self.entity, aspect)
    }

    /// Every row of the entity.
    pub(crate) fn range(&self) -> std::ops::RangeInclusive<RowKey> {
        RowKey::entity_range(Scope::Branch, self.placement.cluster, self.entity)
    }
}

impl ReadView {
    fn placement(&self, entity: EntityId) -> Result<Option<DirectoryRow>, Error> {
        self.rows()
            .get(&directory_key(entity))?
            .map(|row| DirectoryRow::decode(row.cell()))
            .transpose()
    }

    /// `entity` under a disclosure already open.
    pub(crate) fn locate_in(
        &self,
        entity: EntityId,
        disclosure: &Disclosure<'_>,
    ) -> Result<DisclosedLookup<Located>, Error> {
        let Some(placement) = self.placement(entity)? else {
            return Ok(DisclosedLookup::Hidden);
        };
        let located = Located { entity, placement };
        let shape = RowShape::new([]);
        Ok(match disclosure.row(located.row(), &shape)?.is_visible() {
            true => DisclosedLookup::Visible(located),
            false => DisclosedLookup::Hidden,
        })
    }

    /// `entity` under this view's disclosure.
    pub(crate) fn locate(&self, entity: EntityId) -> Result<DisclosedLookup<Located>, Error> {
        self.disclose(|disclosure| self.locate_in(entity, disclosure))
    }

    /// `aspect` of `entity` projected through `disclosure`: the projection
    /// is the visibility check, so an absent entity, an absent row and a
    /// withheld one are all `Hidden`.
    pub(crate) fn projected(
        &self,
        (entity, aspect): (EntityId, SchemaAspectId),
        shape: &RowShape,
        disclosure: &Disclosure<'_>,
    ) -> Result<DisclosedLookup<DisclosedRow>, Error> {
        let Some(placement) = self.placement(entity)? else {
            return Ok(DisclosedLookup::Hidden);
        };
        let at = Located { entity, placement };
        let Some(row) = self.rows().get(&at.key(aspect))? else {
            return Ok(DisclosedLookup::Hidden);
        };
        Ok(match disclosure.project(at.row(), shape, row.cell())? {
            Some(row) => DisclosedLookup::Visible(row),
            None => DisclosedLookup::Hidden,
        })
    }

    /// The stored `aspect` row of a visible entity, before projection.
    pub(crate) fn stored(
        &self,
        at: &Located,
        aspect: SchemaAspectId,
    ) -> Result<Option<Cell>, Error> {
        Ok(self
            .rows()
            .get(&at.key(aspect))?
            .map(|row| row.cell().clone()))
    }
}
