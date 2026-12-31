//! Field-grain reads of a pinned snapshot: a typed projection reads only
//! its own fields' aspects (one placement lookup, one bundle read), and a
//! partition's rows are one contiguous cluster scan.

use worth_authz::DisclosedField;
use worth_id::{EntityId, ScopeKey};
use worth_query_decl::{
    lowering::disclosed_slot, Declares, Disclosed, Entity, EntityRef, FieldRef, FieldType,
    FormulaField, WorthEntity, WorthProjection,
};
use worth_relational::cluster_of;

use super::PinnedSnapshot;
use crate::disclose::{disclose_scan, projected, DisclosedEntity};
use crate::schema::FieldSlot;
use crate::Error;

impl<P> PinnedSnapshot<P> {
    /// Projection `M` of row `id`: only `M`'s fields are disclosed and read,
    /// so [`PinnedSnapshot::aspects_read`] grows by exactly their number.
    /// [`Error::NotFound`] when the row is absent or invisible;
    /// [`Error::Withheld`] when a projected field is not disclosed in full.
    #[inline]
    pub fn project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        self.inner.project::<M>(id)
    }

    /// One `(entity, projection)` pair per distinct visible entity, sorted
    /// by ID. Missing and hidden rows are omitted. A withheld field
    /// refuses the batch.
    #[inline]
    pub fn project_many<M: WorthProjection>(
        &self,
        refs: &[EntityRef<M::Of>],
    ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        self.inner.project_many::<M>(refs)
    }

    /// The value formula field `field` of row `id` evaluates to, as the
    /// reader is disclosed it: disclosed exactly as the formula's source.
    /// Absent until the commit writing the formula settles it, and when it
    /// fails to evaluate.
    #[inline]
    pub fn evaluated<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, FormulaField<T>, I>,
    ) -> Result<Disclosed<T>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.evaluated::<E, T, I>(id, field)
    }

    /// How many field aspects reads through this snapshot (and its clones)
    /// have disclosed: a projection charges exactly the fields it names.
    #[inline]
    pub fn aspects_read(&self) -> Result<u64, Error> {
        self.inner.aspects_read()
    }

    /// Every row of `E` in disclosure scope `scope` the reader may see, in
    /// entity order: one contiguous scan of the scope's cluster, or for a
    /// co-disclosure class, whose rows sit in their owners' clusters, of
    /// the table.
    #[inline]
    pub fn partition<E: WorthEntity>(
        &self,
        scope: ScopeKey,
    ) -> Result<Vec<DisclosedEntity<E>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.partition::<E>(scope)
    }
}

impl crate::read::PinnedCore {
    pub(super) fn project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error> {
        self.project_many::<M>(&[id])?
            .pop()
            .map(|(_, value)| value)
            .ok_or(Error::NotFound(id.id()))
    }

    pub(super) fn project_many<M: WorthProjection>(
        &self,
        refs: &[EntityRef<M::Of>],
    ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error> {
        let pinned = self.pinned()?;
        let ids: Vec<_> = refs.iter().map(|id| id.id()).collect();
        let layout = pinned.core.lowered.layout(M::Of::ENTITY.table())?;
        pinned.read(|view| projected::<M>(view, layout, &ids))
    }

    /// Field `index` of row `id` as the reader is disclosed it: one aspect
    /// read; `None` when the field, or the row, is absent or invisible.
    pub(crate) fn disclosed_field<E: WorthEntity>(
        &self,
        id: EntityRef<E>,
        index: usize,
    ) -> Result<Option<DisclosedField>, Error> {
        let layout = self.pinned()?.core.lowered.layout(E::ENTITY.table())?;
        self.disclosed_cell(id.id(), layout.slot(index)?)
    }

    pub(super) fn evaluated<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, FormulaField<T>, I>,
    ) -> Result<Disclosed<T>, Error> {
        let layout = self.pinned()?.core.lowered.layout(E::ENTITY.table())?;
        let aspect = layout.evaluated.get(&field.index()).copied();
        let aspect = aspect.ok_or(Error::unsupported(layout.name, "a formula field"))?;
        let slot = self.disclosed_cell(
            id.id(),
            FieldSlot {
                aspect,
                members: None,
            },
        )?;
        Ok(disclosed_slot(slot.as_ref(), field.name())?)
    }

    fn disclosed_cell(
        &self,
        id: EntityId,
        slot: FieldSlot,
    ) -> Result<Option<DisclosedField>, Error> {
        self.pinned()?.read(|view| {
            let Some((_, verdicts)) = view.fields(id, &[slot.aspect])? else {
                return Ok(None);
            };
            match verdicts.into_iter().next() {
                Some(verdict) => slot.disclosed(verdict),
                None => Ok(None),
            }
        })
    }

    pub(super) fn aspects_read(&self) -> Result<u64, Error> {
        Ok(self.pinned()?.view()?.aspects_read())
    }

    pub(super) fn partition<E: WorthEntity>(
        &self,
        scope: ScopeKey,
    ) -> Result<Vec<DisclosedEntity<E>>, Error> {
        let pinned = self.pinned()?;
        let layout = pinned.core.lowered.layout(E::ENTITY.table())?;
        pinned.read(|view| {
            let mut rows = Vec::new();
            // A class's rows sit in their owners' clusters, not the scope's.
            let cluster = (!pinned.core.lowered.schema.in_disclosure_class(layout.table))
                .then(|| cluster_of(scope));
            let every: Vec<_> = (0..layout.slots.len()).collect();
            for (row, slots) in disclose_scan(view, (layout, &every), cluster, None)? {
                if row.scope() == scope {
                    rows.push(DisclosedEntity::new(row.entity(), slots));
                }
            }
            Ok(rows)
        })
    }
}
