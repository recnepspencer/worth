//! The one reader of an entity's raw placement in a view's selected rows.
//! Point lookups treat absent and withheld entities alike. A visible
//! lookup mints a [`Located`] for individual aspects. Reading a whole
//! action subject requires the schema's [`ActionSubject`] instead.
//! A diff between two commits
//! (`ReadView::diff_from`) is the one exception: it reads each commit's
//! placements itself, and discloses every row it reports through the
//! view's disclosure.

use std::sync::Arc;

use worth_authz::{DisclosedRow, Disclosure, RowRef, RowShape};
use worth_id::{EntityId, SchemaAspectId};

use super::fields::disclosable;
use super::ReadView;
use crate::rows::{aspect_key, DirectoryRow, EntityBundle, RowKey, StoredCell, PRESENCE};
use crate::schema::ActionSubject;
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

    /// The cluster the entity is placed in.
    pub(crate) fn cluster(&self) -> u64 {
        self.placement.cluster
    }

    /// The key of the entity's `aspect` row.
    pub(crate) fn key(&self, aspect: SchemaAspectId) -> RowKey {
        aspect_key(self.placement, self.entity, aspect)
    }
}

impl ReadView {
    /// `entity` under a disclosure already open.
    pub(crate) fn locate_in(
        &self,
        entity: EntityId,
        disclosure: &Disclosure<'_>,
    ) -> Result<DisclosedLookup<Located>, Error> {
        let Some(placement) = self.rows().placement(entity)? else {
            return Ok(DisclosedLookup::Hidden);
        };
        Self::disclose_placement(entity, placement, disclosure)
    }

    /// A directory scan already has the placement a point read looks up.
    pub(super) fn disclose_placement(
        entity: EntityId,
        placement: DirectoryRow,
        disclosure: &Disclosure<'_>,
    ) -> Result<DisclosedLookup<Located>, Error> {
        let located = Located { entity, placement };
        let shape = RowShape::new([]);
        Ok(match disclosure.row(located.row(), &shape)?.is_visible() {
            true => DisclosedLookup::Visible(located),
            false => DisclosedLookup::Hidden,
        })
    }

    /// A plan needs the entire declared shape, including absent optional fields.
    pub(crate) fn action_subject(
        &self,
        entity: EntityId,
    ) -> Result<Option<(ActionSubject, u64)>, Error> {
        self.disclose(|disclosure| {
            let Some(at) = self.rows().placement(entity)? else {
                return Ok(None);
            };
            let row = RowRef::new(entity, at.scope);
            Ok(self
                .schema
                .observes_subject(disclosure, row)?
                .map(|subject| (subject, at.cluster)))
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
        Ok(
            match self.projected_bundle(entity, aspect, shape, disclosure)? {
                Some(DisclosedLookup::Visible((row, _))) => DisclosedLookup::Visible(row),
                None | Some(DisclosedLookup::Hidden) => DisclosedLookup::Hidden,
            },
        )
    }

    /// Only visible rows reach the predicate. Physical work includes
    /// hidden candidates, while a withheld aspect leaves no reader count.
    pub(super) fn visit_projected(
        &self,
        ids: Vec<EntityId>,
        aspect: SchemaAspectId,
        shape: &RowShape,
        disclosure: &Disclosure<'_>,
        mut visit: impl FnMut(&DisclosedRow, &EntityBundle) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let (mut physical, mut observed) = (0, 0);
        for entity in ids {
            let Some(candidate) = self.projected_bundle(entity, aspect, shape, disclosure)? else {
                continue;
            };
            physical += 1;
            if let DisclosedLookup::Visible((row, bundle)) = candidate {
                observed += usize::from(row.observed());
                visit(&row, &bundle)?;
            }
        }
        self.note_projected(physical, observed);
        Ok(())
    }

    /// Keep the bundle with a visible projection for the other requested
    /// fields. Only the physical count distinguishes a missing aspect
    /// from a hidden one.
    fn projected_bundle(
        &self,
        entity: EntityId,
        aspect: SchemaAspectId,
        shape: &RowShape,
        disclosure: &Disclosure<'_>,
    ) -> Result<Option<DisclosedLookup<(DisclosedRow, Arc<EntityBundle>)>>, Error> {
        let Some(placement) = self.rows().placement(entity)? else {
            return Ok(None);
        };
        let at = Located { entity, placement };
        let Some(bundle) = self.rows().bundle(&at.key(PRESENCE))? else {
            return Ok(None);
        };
        let Some(cell) = bundle.cell(aspect) else {
            return Ok(None);
        };
        if !self
            .schema()
            .pick_disclosed(self.rows(), disclosure, entity, aspect)?
        {
            return Ok(Some(DisclosedLookup::Hidden));
        }
        let values = disclosable(disclosure, self.rows().pages(), (at.row(), shape), cell)?;
        Ok(Some(
            match disclosure.project(at.row(), shape, &values)? {
                Some(row) => DisclosedLookup::Visible((row, bundle)),
                None => DisclosedLookup::Hidden,
            },
        ))
    }

    /// The stored `aspect` row of a visible entity, before projection.
    pub(crate) fn stored(
        &self,
        at: &Located,
        aspect: SchemaAspectId,
    ) -> Result<Option<StoredCell>, Error> {
        Ok(self
            .rows()
            .get(&at.key(aspect))?
            .map(|row| row.cell().clone()))
    }
}
