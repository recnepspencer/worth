//! The common disclosed reads. A sealed borrow prevents a generic reader
//! from extracting a cloneable pin out of a borrowed preview.
use worth_id::{EntityId, ScopeKey, Stamp};
use worth_query_decl::{
    lowering::AllOpen, lowering::BlobSlot, CheckVerdict, Declares, Disclosed, Entity, EntityRef, FieldRef,
    FormulaField, GroupRef, Index, IndexProbe, Naming, Producer, Query, Record, Reduced, Reduction,
    Relation, SettledProducer, lowering::SplitsWith, WorthAspect, WorthCheck, WorthEntity, WorthIndex,
    WorthNameDiscriminator, WorthProjection, WorthQuery, WorthReduction, WorthRelation, WorthRow,
};
use worth_relational::{
    EdgeDirection, EntityLineage, EntityName, NameSelection, PageRoutes, ResolvedName, WalkLimit,
};
use worth_store::BlobReader;

use crate::disclose::DisclosedEntity;
use crate::query::{Cursor, QueryPage, Ranked, Window};
use crate::{EdgeChange, Error, RowChange};

mod neighborhood;
mod source;
use super::{
    pairs::{PairsOf, Side},
    NeighborBatch, PinnedSnapshot, SettledPage, Walk,
};

use neighborhood::neighborhood;
use worth_query_decl::{lowering::EndRef, FieldType, PairProducer, WorthPairProducer, WorthSettledRow};

/// Disclosed reads common to a published pin and a borrowed settled preview.
/// A preview cannot be cloned, persisted or used to read live lease state.
// v2-guard: law-trait
pub trait SnapshotRead<P>: source::Source<P> {
    /// Look up an owner-relative occurrence. Invisible and absent children coincide.
    fn get_child<E: worth_query_decl::lowering::ClassChild>(
        &self,
        owner: EntityRef<E::Owner>,
        key: &[u8],
    ) -> Result<Option<EntityRef<E>>, Error>
    where
        P: Declares<Entity, E>,
    {
        let id = EntityRef::new(worth_relational::class_child_id(
            E::ENTITY.table(),
            owner.id(),
            key,
        ))?;
        Ok(self.exists(id)?.then_some(id))
    }

    fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        self.snapshot().inner.name_of(entity)
    }

    fn lineage_of<E: WorthEntity>(
        &self,
        entity: EntityRef<E>,
    ) -> Result<Option<EntityLineage<EntityRef<E>>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.snapshot().inner.lineage_of::<E>(entity)
    }

    fn verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
        self.snapshot().inner.verify_name(bytes)
    }

    fn picked<E: WorthEntity, F: worth_query_decl::lowering::NameField, const I: u16>(
        &self,
        row: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<super::Picked<<F::Scheme as worth_query_decl::WorthNamingScheme>::Target>, Error>
    where
        P: Declares<Entity, E>,
        <F::Scheme as worth_query_decl::WorthNamingScheme>::Target: WorthEntity,
    {
        self.snapshot().inner.picked(row, field)
    }

    fn broken_references<G: worth_query_decl::WorthReferenceGate, O: WorthEntity>(
        &self,
        owner: EntityRef<O>,
    ) -> Result<Vec<super::BrokenPick>, Error>
    where
        P: Declares<Entity, O>,
    {
        self.snapshot().inner.broken_references::<G, O>(owner)
    }

    fn resolve_name(
        &self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        self.snapshot().inner.resolve_name(name, selection)
    }

    fn resolve_side<S, D>(
        &self,
        name: EntityName,
        role: S::Role,
        side: &D,
    ) -> Result<ResolvedName<EntityId>, Error>
    where
        S: SplitsWith<D>,
        S::Target: WorthEntity,
        D: WorthNameDiscriminator<Role = S::Role>,
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
    {
        self.snapshot().inner.resolve_side::<S, D>(name, role, side)
    }

    /// Read an open row. Hidden and absent rows both return None.
    fn get_row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<Option<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.snapshot().inner.get_row::<E>(id)
    }

    /// Read an open row, returning a not-found error if it is absent or hidden.
    fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<Entity, E>,
    {
        self.snapshot().inner.row::<E>(id)
    }

    /// Read the row with each field disclosed according to the reader’s authority.
    fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<Entity, E>,
    {
        self.snapshot().inner.view::<E>(id)
    }

    /// Hidden and absent rows both return None.
    fn get_view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<E::View>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.snapshot().inner.get_view(id)
    }

    /// An invisible row discloses every field as absent.
    fn field<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Disclosed<T>, Error>
    where
        P: Declares<Entity, E>,
    {
        let slot = self.snapshot().inner.disclosed_field(id, field.index())?;
        Ok(worth_query_decl::lowering::disclosed_slot(
            slot.as_ref(),
            field.name(),
        )?)
    }

    fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error>
    where
        P: Declares<Entity, E>,
    {
        self.snapshot().inner.exists::<E>(id)
    }

    fn stamp<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<Stamp>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.snapshot().inner.stamp::<E>(id)
    }

    fn aspect<R: WorthAspect>(
        &self,
        entity: EntityRef<R::Of>,
    ) -> Result<Option<DisclosedEntity<R>>, Error>
    where
        P: Declares<Record, R>,
    {
        self.snapshot().inner.aspect::<R>(entity)
    }

    /// The value formula field `field` of row `id` evaluates to, as the
    /// reader is disclosed it: disclosed exactly as the formula's source.
    /// Absent until the commit writing the formula settles it, and when it
    /// fails to evaluate.
    fn formula_value<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, FormulaField<T>, I>,
    ) -> Result<Disclosed<T>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.snapshot().inner.formula_value::<E, T, I>(id, field)
    }

    /// Fold a declared group in its total order. Missing field or owner
    /// rights withhold even the distinction between empty and occupied.
    fn reduction<R: WorthReduction>(
        &self,
        at: &GroupRef<R::Group>,
    ) -> Result<Reduced<R::Summary>, Error>
    where
        P: Declares<Reduction, R>,
    {
        self.snapshot().inner.reduction::<R>(at)
    }
    fn output<W: SettledProducer>(
        &self,
        subject: impl worth_query_decl::SubjectRef<P, Subject = W::Subject>,
    ) -> Result<Option<W::Output>, Error>
    where
        P: Declares<Producer, W>,
    {
        let (id, group) = subject.subject()?;
        self.snapshot().inner.output::<W>(id, group, |_| {})
    }

    fn check<W: WorthCheck>(
        &self,
        subject: impl worth_query_decl::SubjectRef<P, Subject = W::Subject>,
    ) -> Result<CheckVerdict, Error>
    where
        P: Declares<Producer, W>,
    {
        super::PinnedCore::verdict::<W>(self.output::<W>(subject))
    }

    fn project<M: WorthProjection>(&self, id: EntityRef<M::Of>) -> Result<M, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        self.snapshot().inner.project::<M>(id)
    }

    /// Project the requested rows under the same disclosure fence.
    fn project_many<M: WorthProjection>(
        &self,
        refs: &[EntityRef<M::Of>],
    ) -> Result<Vec<(EntityRef<M::Of>, M)>, Error>
    where
        P: Declares<Entity, M::Of>,
    {
        self.snapshot().inner.project_many::<M>(refs)
    }

    /// Read the first page in the declared order.
    fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.snapshot().inner.run_query(query, Window::First, None)
    }

    /// Continue from the authenticated cursor for this query.
    fn query_after<Q: WorthQuery>(
        &self,
        query: Q,
        cursor: &Cursor,
    ) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.snapshot()
            .inner
            .run_query(query, Window::After(cursor), None)
    }

    fn search<I: WorthIndex<On: WorthEntity>>(
        &self,
        terms: &[&str],
        limit: usize,
    ) -> Result<Vec<Ranked<I::On>>, Error>
    where
        P: Declares<Index, I>,
    {
        self.snapshot().inner.search::<I>(terms, limit)
    }

    fn probe<I: WorthIndex<On: WorthEntity>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        P: Declares<Index, I>,
    {
        self.snapshot().inner.probe::<I>(probe)
    }

    neighborhood!(neighbors, neighbors_many, From, To, Out);
    neighborhood!(neighbors_in, neighbors_in_many, To, From, In);

    fn edge<R: WorthRelation>(
        &self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<bool, Error>
    where
        P: Declares<Relation, R>,
    {
        self.snapshot().inner.edge::<R>(from, to)
    }

    fn walk<R>(
        &self,
        from: EntityRef<R::From>,
        direction: EdgeDirection,
        limit: WalkLimit,
    ) -> Result<Walk<R::From>, Error>
    where
        R: WorthRelation<To = <R as WorthRelation>::From>,
        P: Declares<Relation, R>,
    {
        self.snapshot().inner.walk::<R>(from, direction, limit)
    }

    #[must_use = "an incomplete traversal cannot establish absence"]
    fn reaches<R: worth_query_decl::WorthReach>(
        &self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error>
    where
        P: Declares<worth_query_decl::Reach, R>,
    {
        self.snapshot().inner.reaches::<R>(from, to)
    }

    /// Open the blob selected by the disclosed field on this snapshot.
    fn open_blob<E: WorthEntity + WorthRow, F: BlobSlot, const I: u16>(
        &self,
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Option<BlobReader>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.snapshot().inner.open_blob::<E, F, I>(id, field)
    }

    fn partition<E: WorthEntity>(&self, scope: ScopeKey) -> Result<Vec<DisclosedEntity<E>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.snapshot().inner.partition::<E>(scope)
    }

    /// Read the complete disclosed result without a page boundary.
    fn query_all<Q: WorthQuery>(&self, query: Q) -> Result<Vec<DisclosedEntity<Q::From>>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.snapshot()
            .inner
            .run_query(query, Window::All, None)
            .map(QueryPage::into_rows)
    }

    neighborhood::pairs!(pairs_of, Left, None);
    neighborhood::pairs!(pairs_of_right, Right, None);
    neighborhood::pairs!(pairs_of_within, Left, Some(clearance), clearance);

    fn settled_pairs_in<W: WorthPairProducer>(
        &self,
        probe: &IndexProbe,
        clearance: f64,
    ) -> Result<SettledPage<W::Row>, Error>
    where
        P: Declares<PairProducer, W>,
    {
        self.snapshot().inner.paired::<W>(
            &PairsOf::window::<W>(probe, clearance)?,
            &mut PageRoutes::default(),
        )
    }

    fn settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<SettledPage<I::On>, Error>
    where
        P: Declares<Index, I>,
    {
        self.snapshot().inner.settled::<I>(probe)
    }

    /// Compare disclosed rows with an earlier published pin.
    fn diff_from(&self, earlier: &PinnedSnapshot<P>) -> Result<Vec<RowChange>, Error> {
        self.snapshot().inner.row_changes(&earlier.inner)
    }

    /// Compare disclosed edges with an earlier published pin.
    fn edge_diff_from(&self, earlier: &PinnedSnapshot<P>) -> Result<Vec<EdgeChange>, Error> {
        self.snapshot().inner.edge_changes(&earlier.inner)
    }
}
impl<P, S: source::Source<P>> SnapshotRead<P> for S {}
