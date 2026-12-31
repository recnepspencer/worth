//! What a recipe reads through: its own declared reads, each recorded as it
//! is made, and the answers of the questions it declares.

use worth_exec::Work;
use worth_query_decl::{
    lowering::AllOpen, lowering::ClassChild, lowering::FieldId, lowering::ReductionDecl, Declares,
    Entity, EntityRef, WorthEntity, WorthProjection, WorthRow,
};
use worth_relational::FieldSelection;

use super::super::PinnedCore;
use crate::home::Call;
use crate::{Demanded, Error};

/// The reads of one recipe `W` of program `P` on one snapshot. It reads the
/// rows, relations and indexes `W` declares, asks the questions `W` declares
/// it uses, and refuses the rest. A refusal the recipe handles still counts:
/// nothing that rests on an unreadable input is kept.
pub struct Confined<'s, P, W> {
    pub(super) inner: ConfinedCore<'s>,
    pub(super) program: std::marker::PhantomData<fn(P, W) -> (P, W)>,
}

#[derive(Clone, Copy)]
pub(super) struct ConfinedCore<'s> {
    pub(super) call: &'s Call<'s>,
    pub(super) snapshot: &'s PinnedCore,
    pub(super) reads: &'s Footprint,
}

/// The reads one declaration admits.
pub(super) struct Footprint {
    pub(super) recipe: &'static str,
    pub(super) rows: Vec<&'static str>,
    pub(super) reductions: Vec<ReductionDecl>,
    pub(super) outputs: Vec<&'static str>,
    /// The only fields it reads, under a declared field ceiling.
    pub(super) fields: Option<&'static [FieldId]>,
}

impl Footprint {
    pub(super) fn of(decl: worth_query_decl::lowering::ProducerDecl) -> Self {
        let inputs = decl.inputs();
        Self {
            recipe: decl.name(),
            rows: inputs.rows,
            outputs: inputs.upstream,
            reductions: inputs.reductions,
            fields: decl.memo_footprint().map(|ceiling| ceiling.fields()),
        }
    }
}

impl<'a, P, W> Confined<'a, P, W> {
    #[inline]
    pub(super) fn new(inner: ConfinedCore<'a>) -> Self {
        Self {
            inner,
            program: std::marker::PhantomData,
        }
    }

    /// The same reads, for a domain crate that names only its own part.
    #[inline]
    pub fn part<M: worth_query_decl::WorthPart>(&self) -> Confined<'a, M, W>
    where
        P: worth_query_decl::Contains<M>,
    {
        Confined::new(self.inner)
    }

    /// Lends the work of the request asking this question, for a callback
    /// that charges its own computation. A stop it met ends this recipe and
    /// every one around it, whatever `run` answers.
    pub fn with_work<T, R>(
        &self,
        run: impl FnOnce(&Confined<'_, P, W>, &Work) -> Result<T, Demanded<R>>,
    ) -> Result<T, Demanded<R>> {
        let call = self.inner.call;
        call.running().map_err(Demanded::Stopped)?;
        let answer = run(self, call.work);
        call.running().map_err(Demanded::Stopped)?;
        call.ended(answer)
    }

    /// Optional full row, as in [`crate::SnapshotRead::get_row`].
    #[inline]
    pub fn get_row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<Option<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.get_row::<E>(id)
    }

    /// Required full row, as in [`crate::SnapshotRead::row`].
    #[inline]
    pub fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.row::<E>(id)
    }

    /// Disclosed view, as in [`crate::SnapshotRead::view`].
    #[inline]
    pub fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.view::<E>(id)
    }

    /// Disclosed view where the row exists. A hidden row answers as an
    /// absent one, and the answer depends on its absence.
    #[inline]
    pub fn get_view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<E::View>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.get_view::<E>(id)
    }

    #[inline]
    pub fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.exists::<E>(id)
    }

    /// The occurrence under this owner and semantic key, if there is one.
    #[inline]
    pub fn get_child<E: ClassChild>(
        &self,
        owner: EntityRef<E::Owner>,
        key: &[u8],
    ) -> Result<Option<EntityRef<E>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.get_child::<E>(owner, key)
    }

    /// Project the selected fields of one row. Missing and withheld results
    /// have the same meaning as on the pin.
    #[inline]
    pub fn project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        self.inner.project::<M>(id)
    }

    /// Track every requested identity, including those omitted from the result.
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
}

impl ConfinedCore<'_> {
    /// Refuses a read of a whole `row` the recipe does not declare, or of
    /// any under a field ceiling.
    pub(super) fn admit(&self, row: &'static str) -> Result<(), Error> {
        self.admit_source(row, self.reads.fields.is_none())
    }

    pub(super) fn admit_fields(&self, row: &'static str, indices: &[usize]) -> Result<(), Error> {
        let within = self.reads.fields.is_none_or(|fields| {
            (indices.iter()).all(|&i| fields.iter().any(|f| f.row() == row && f.index() == i))
        });
        self.admit_source(row, within)
    }

    pub(super) fn admit_source(&self, row: &'static str, allowed: bool) -> Result<(), Error> {
        match allowed && self.reads.rows.contains(&row) {
            true => Ok(()),
            false => Err(self.outside(row)),
        }
    }

    pub(super) fn outside(&self, row: &'static str) -> Error {
        worth_query_runtime::error_from_inner(worth_query_runtime::ErrorInner::OutsideFootprint {
            reading: self.reads.recipe,
            reduction: None,
            row,
        })
    }

    fn get_row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<Option<E>, Error> {
        self.whole::<E, _>(id, || self.snapshot.get_row(id))
    }

    fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error> {
        self.whole::<E, _>(id, || self.snapshot.row(id))
    }

    fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error> {
        self.whole::<E, _>(id, || self.snapshot.view(id))
    }

    fn get_view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<E::View>, Error> {
        self.whole::<E, _>(id, || self.snapshot.get_view(id))
    }

    /// Reads one whole row, recorded first so that its absence counts too.
    fn whole<E: WorthEntity, T>(
        &self,
        id: EntityRef<E>,
        read: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.call.read(|| {
            self.admit(E::ROW_NAME)?;
            self.observe_row(id.id(), FieldSelection::Whole);
            self.record_row(id.id());
            read()
        })
    }

    fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error> {
        self.call.read(|| {
            self.observe_fields(id.id(), &[])?;
            self.snapshot.exists(id)
        })
    }

    fn get_child<E: ClassChild>(
        &self,
        owner: EntityRef<E::Owner>,
        key: &[u8],
    ) -> Result<Option<EntityRef<E>>, Error> {
        self.call.read(|| {
            let table = E::ENTITY.table();
            let id = worth_relational::class_child_id(table, owner.id(), key);
            let id = EntityRef::new(id)?;
            self.observe_fields(id.id(), &[])?;
            Ok(self.snapshot.exists(id)?.then_some(id))
        })
    }

    fn project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error> {
        self.call.read(|| {
            self.observe_fields(id.id(), M::FIELDS)?;
            self.snapshot.project::<M>(id)
        })
    }

    fn project_many<M: WorthProjection>(
        &self,
        refs: &[EntityRef<M::Of>],
    ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error> {
        self.call.read(|| {
            self.admit_fields(M::Of::ROW_NAME, M::FIELDS)?;
            for id in refs {
                self.observe_fields(id.id(), M::FIELDS)?;
            }
            self.snapshot.project_many::<M>(refs)
        })
    }
}
