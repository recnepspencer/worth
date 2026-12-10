//! The typed reads of a pinned snapshot (DX-027): each answered from the
//! one immutable commit it pinned and disclosed to one principal.

use worth_authz::DisclosedField;
use worth_id::{EntityId, Stamp};
use worth_query_decl::{
    decode_atomic, AllOpen, Declares, EntityRef, WorthAspect, WorthEntity, WorthIndex,
    WorthProducer, WorthQuery, WorthRelation,
};
use worth_relational::{EntityName, NameSelection, ResolvedName, WalkDirection};

use super::PinnedSnapshot;
use crate::disclose::{disclose_row, record_slots, DisclosedEntity};
use crate::query::{self, Cursor, Probe, QueryCall, QueryPage, Ranked};
use crate::Error;

impl<P> PinnedSnapshot<P> {
    /// Row `id` in full, for an entity whose every field is open ([`AllOpen`];
    /// read any other with [`PinnedSnapshot::row`]). [`Error::NotFound`]
    /// when it does not exist or is invisible to the reader.
    pub fn get<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<E>,
    {
        self.disclosed(id)?.decode()
    }

    /// Row `id` as the reader observes it: its [`WorthEntity::View`], where
    /// each field the reader may be refused says so in its type.
    /// [`Error::NotFound`] when it does not exist or is invisible to the
    /// reader.
    pub fn row<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<E>,
    {
        Ok(E::view(self.disclosed(id)?.slots())?)
    }

    /// Row `id` field by field as disclosed.
    pub(crate) fn disclosed<E: WorthEntity>(
        &self,
        id: EntityRef<E>,
    ) -> Result<DisclosedEntity<E>, Error> {
        let pinned = self.pinned();
        let layout = pinned.core.lowered.layout(E::ENTITY.table())?;
        match disclose_row(&*pinned.view()?, layout, id.id())? {
            Some((_, slots)) => Ok(DisclosedEntity::new(id.id(), slots)),
            None => Err(Error::NotFound(id.id())),
        }
    }

    /// Whether row `id` exists and is visible to the reader.
    pub fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error>
    where
        P: Declares<E>,
    {
        Ok(self.pinned().view()?.exists(id.id())?)
    }

    /// The newest stamp of row `id`, for an action's
    /// [`crate::Draft::expect_stamp`]; `None`
    /// when it is absent or invisible.
    pub fn stamp<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<Stamp>, Error>
    where
        P: Declares<E>,
    {
        Ok(self.pinned().view()?.stamp(id.id())?)
    }

    /// Aspect record `R` of row `entity` as the reader observes it; `None`
    /// when the row holds no such aspect, [`Error::NotFound`] when the row
    /// does not exist or is invisible to the reader.
    pub fn aspect<R: WorthAspect>(
        &self,
        entity: EntityRef<R::Of>,
    ) -> Result<Option<DisclosedEntity<R>>, Error>
    where
        P: Declares<R>,
    {
        let pinned = self.pinned();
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
    pub fn produced<W: WorthProducer, E: WorthEntity>(
        &self,
        entity: EntityRef<E>,
    ) -> Result<Option<W::Output>, Error>
    where
        P: Declares<W> + Declares<E>,
    {
        let pinned = self.pinned();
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
    pub fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Q>,
    {
        let call = QueryCall {
            decl: &Q::QUERY,
            params: query.into_params()?,
            after: None,
        };
        query::run(self.pinned(), call)
    }

    /// The page of `query` after `cursor`, disclosed afresh: a grant
    /// revoked since the previous page already applies.
    pub fn query_after<Q: WorthQuery>(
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
        query::run(self.pinned(), call)
    }

    /// The `limit` best rows of BM25 index `I` for `terms`.
    pub fn search<I: WorthIndex>(
        &self,
        terms: &[&str],
        limit: usize,
    ) -> Result<Vec<Ranked<I::On>>, Error>
    where
        P: Declares<I>,
    {
        query::search(self.pinned(), I::INDEX.name(), terms, limit)
    }

    /// The rows postings or interval index `I` answers for `probe`.
    pub fn probe<I: WorthIndex>(&self, probe: &Probe) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        P: Declares<I>,
    {
        query::probe(self.pinned(), I::INDEX.name(), probe)
    }

    /// The visible rows reachable from `from` over relation `R`, breadth
    /// first, with their depth.
    pub fn walk<R: WorthRelation>(
        &self,
        from: EntityId,
        direction: WalkDirection,
    ) -> Result<Vec<(usize, EntityId)>, Error>
    where
        P: Declares<R>,
    {
        let relation = self.pinned().core.lowered.relation(R::RELATION.name())?;
        Ok(self.pinned().view()?.walk(relation, direction, from)?)
    }

    /// The visible closure of `roots` over relation `R`.
    pub fn closure<R: WorthRelation>(
        &self,
        roots: &[EntityId],
        direction: WalkDirection,
    ) -> Result<Vec<(usize, EntityId)>, Error>
    where
        P: Declares<R>,
    {
        let relation = self.pinned().core.lowered.relation(R::RELATION.name())?;
        Ok(self.pinned().view()?.closure(relation, direction, roots)?)
    }

    /// Whether `to` is reachable from `from` over relation `R` through
    /// rows the reader may see.
    pub fn reaches<R: WorthRelation>(&self, from: EntityId, to: EntityId) -> Result<bool, Error>
    where
        P: Declares<R>,
    {
        let relation = self.pinned().core.lowered.relation(R::RELATION.name())?;
        Ok(self.pinned().view()?.reaches(relation, from, to)?)
    }

    /// The persistent name `entity` holds, if it is visible and named.
    pub fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        Ok(self.pinned().view()?.name_of(entity)?)
    }

    /// What `name` names now, through splits, merges and retirement.
    pub fn resolve_name(
        &self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        Ok(self.pinned().view()?.resolve(name, selection)?)
    }

    /// The entity name `bytes` encode, if the reader may see it.
    pub fn verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
        Ok(self.pinned().view()?.verify_name(bytes)?)
    }
}
