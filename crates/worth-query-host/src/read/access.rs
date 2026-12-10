//! The read surface sessions and pinned snapshots share (DX-027): one set
//! of typed reads, each pinned to one immutable commit and disclosed to
//! one principal.

use worth_authz::DisclosedField;
use worth_id::{EntityId, Stamp};
use worth_query_decl::{
    decode_atomic, Declares, EntityRef, WorthAspect, WorthEntity, WorthIndex, WorthProducer,
    WorthQuery, WorthRelation,
};
use worth_relational::{EntityName, NameSelection, ResolvedName, WalkDirection};

use super::PinnedSnapshot;
use crate::disclose::{disclose_row, record_slots, DisclosedEntity};
use crate::query::{self, Cursor, Probe, QueryCall, QueryPage, Ranked};
use crate::Error;

/// Typed, disclosed reads of program `P`. A [`Session`](crate::Session)
/// answers each call from its branch head at the call; a
/// [`PinnedSnapshot`] answers every call from the one commit it pinned.
// v2-guard: law-trait
pub trait ReadAccess<P> {
    /// The snapshot the next read is answered from.
    fn pin(&self) -> Result<PinnedSnapshot<P>, Error>;

    /// Row `id` in full. [`Error::NotFound`] when it does not exist or is
    /// invisible to the reader; [`Error::Withheld`] when a field is not
    /// disclosed to it (read it with [`ReadAccess::read`]).
    fn get<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<E>,
    {
        self.read(id)?.decode()
    }

    /// Row `id` as the reader observes it, field by field.
    fn read<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<DisclosedEntity<E>, Error>
    where
        P: Declares<E>,
    {
        let snapshot = self.pin()?;
        let pinned = snapshot.pinned();
        let layout = pinned.core.lowered.layout(E::ENTITY.table())?;
        match disclose_row(&*pinned.view()?, layout, id.id())? {
            Some((_, slots)) => Ok(DisclosedEntity::new(id.id(), slots)),
            None => Err(Error::NotFound(id.id())),
        }
    }

    /// Whether row `id` exists and is visible to the reader.
    fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error>
    where
        P: Declares<E>,
    {
        Ok(self.pin()?.pinned().view()?.exists(id.id())?)
    }

    /// The newest stamp of row `id`, for a batch's `expect_stamp`; `None`
    /// when it is absent or invisible.
    fn stamp<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<Stamp>, Error>
    where
        P: Declares<E>,
    {
        Ok(self.pin()?.pinned().view()?.stamp(id.id())?)
    }

    /// Aspect record `R` of row `entity` as the reader observes it; `None`
    /// when the row holds no such aspect, [`Error::NotFound`] when the row
    /// does not exist or is invisible to the reader.
    fn aspect<R: WorthAspect>(
        &self,
        entity: EntityRef<R::Of>,
    ) -> Result<Option<DisclosedEntity<R>>, Error>
    where
        P: Declares<R>,
    {
        let snapshot = self.pin()?;
        let pinned = snapshot.pinned();
        if !pinned.view()?.exists(entity.id())? {
            return Err(Error::NotFound(entity.id()));
        }
        let aspect = pinned.core.lowered.aspect(R::NAME)?;
        Ok(pinned
            .view()?
            .get(entity.id(), aspect.aspect)?
            .map(|row| DisclosedEntity::new(entity.id(), record_slots(aspect.fields, &row))))
    }

    /// Required producer `W`'s output on row `entity`, settled in the
    /// commit the snapshot pinned; `None` before it first settles there.
    /// [`Error::NotFound`] when the row does not exist or is invisible to
    /// the reader, [`Error::Withheld`] when the output reads a field the
    /// reader may not observe.
    fn produced<W: WorthProducer, E: WorthEntity>(
        &self,
        entity: EntityRef<E>,
    ) -> Result<Option<W::Output>, Error>
    where
        P: Declares<W> + Declares<E>,
    {
        let snapshot = self.pin()?;
        let pinned = snapshot.pinned();
        let (table, aspect) = pinned.core.lowered.produced(W::NAME)?;
        if table != E::ENTITY.table() {
            return Err(Error::unsupported(
                W::NAME,
                "the producer settles over the rows of another entity",
            ));
        }
        let view = pinned.view()?;
        if !view.exists(entity.id())? {
            return Err(Error::NotFound(entity.id()));
        }
        let Some(row) = view.get(entity.id(), aspect)? else {
            return Ok(None);
        };
        match row.field(0) {
            Some(DisclosedField::Value(value)) => Ok(Some(decode_atomic(value)?)),
            Some(_) => Err(Error::Withheld { field: W::NAME }),
            None => Ok(None),
        }
    }

    /// The first page of declared query `Q`.
    fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Q>,
    {
        let call = QueryCall {
            decl: &Q::QUERY,
            params: query.into_params()?,
            after: None,
        };
        query::run(self.pin()?.pinned(), call)
    }

    /// The page of `query` after `cursor`, disclosed afresh: a grant
    /// revoked since the previous page already applies.
    fn query_after<Q: WorthQuery>(
        &self,
        query: Q,
        cursor: &Cursor,
    ) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Q>,
    {
        let call = QueryCall {
            decl: &Q::QUERY,
            params: query.into_params()?,
            after: Some(cursor),
        };
        query::run(self.pin()?.pinned(), call)
    }

    /// The `limit` best rows of BM25 index `I` for `terms`.
    fn search<I: WorthIndex>(
        &self,
        terms: &[&str],
        limit: usize,
    ) -> Result<Vec<Ranked<I::On>>, Error>
    where
        P: Declares<I>,
    {
        query::search(self.pin()?.pinned(), I::INDEX.name(), terms, limit)
    }

    /// The rows postings or interval index `I` answers for `probe`.
    fn probe<I: WorthIndex>(&self, probe: &Probe) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        P: Declares<I>,
    {
        query::probe(self.pin()?.pinned(), I::INDEX.name(), probe)
    }

    /// The visible rows reachable from `from` over relation `R`, breadth
    /// first, with their depth.
    fn walk<R: WorthRelation>(
        &self,
        from: EntityId,
        direction: WalkDirection,
    ) -> Result<Vec<(usize, EntityId)>, Error>
    where
        P: Declares<R>,
    {
        let snapshot = self.pin()?;
        let relation = snapshot
            .pinned()
            .core
            .lowered
            .relation(R::RELATION.name())?;
        Ok(snapshot.pinned().view()?.walk(relation, direction, from)?)
    }

    /// The visible closure of `roots` over relation `R`.
    fn closure<R: WorthRelation>(
        &self,
        roots: &[EntityId],
        direction: WalkDirection,
    ) -> Result<Vec<(usize, EntityId)>, Error>
    where
        P: Declares<R>,
    {
        let snapshot = self.pin()?;
        let relation = snapshot
            .pinned()
            .core
            .lowered
            .relation(R::RELATION.name())?;
        Ok(snapshot
            .pinned()
            .view()?
            .closure(relation, direction, roots)?)
    }

    /// Whether `to` is reachable from `from` over relation `R` through
    /// rows the reader may see.
    fn reaches<R: WorthRelation>(&self, from: EntityId, to: EntityId) -> Result<bool, Error>
    where
        P: Declares<R>,
    {
        let snapshot = self.pin()?;
        let relation = snapshot
            .pinned()
            .core
            .lowered
            .relation(R::RELATION.name())?;
        Ok(snapshot.pinned().view()?.reaches(relation, from, to)?)
    }

    /// The persistent name `entity` holds, if it is visible and named.
    fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        Ok(self.pin()?.pinned().view()?.name_of(entity)?)
    }

    /// What `name` names now, through splits, merges and retirement.
    fn resolve_name(
        &self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        Ok(self.pin()?.pinned().view()?.resolve(name, selection)?)
    }

    /// The entity name `bytes` encode, if the reader may see it.
    fn verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
        Ok(self.pin()?.pinned().view()?.verify_name(bytes)?)
    }
}
