//! The read surface sessions and pinned snapshots share (DX-027): one set
//! of typed reads, each pinned to one immutable commit and disclosed to
//! one principal.

use worth_id::{EntityId, Stamp};
use worth_query_decl::{EntityRef, WorthEntity, WorthIndex, WorthQuery, WorthRelation};
use worth_relational::{EntityName, NameSelection, ResolvedName, WalkDirection};

use super::{DisclosedEntity, PinnedSnapshot};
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
    fn get<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E, Error> {
        self.read(id)?.decode()
    }

    /// Row `id` as the reader observes it, field by field.
    fn read<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<DisclosedEntity<E>, Error> {
        let snapshot = self.pin()?;
        let pinned = snapshot.pinned();
        let layout = pinned.core.lowered.layout(E::NAME)?;
        match super::disclose_row(&pinned.view, layout, id.id())? {
            Some((_, slots)) => Ok(DisclosedEntity::new(id.id(), slots)),
            None => Err(Error::NotFound(id.id())),
        }
    }

    /// Whether row `id` exists and is visible to the reader.
    fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error> {
        Ok(self.pin()?.pinned().view.exists(id.id())?)
    }

    /// The newest stamp of row `id`, for a batch's `expect_stamp`; `None`
    /// when it is absent or invisible.
    fn stamp<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<Stamp>, Error> {
        Ok(self.pin()?.pinned().view.stamp(id.id())?)
    }

    /// The first page of declared query `Q`.
    fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error> {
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
    ) -> Result<QueryPage<Q::From>, Error> {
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
    ) -> Result<Vec<Ranked<I::On>>, Error> {
        query::search(self.pin()?.pinned(), I::INDEX.name(), terms, limit)
    }

    /// The rows postings or interval index `I` answers for `probe`.
    fn probe<I: WorthIndex>(&self, probe: &Probe) -> Result<Vec<DisclosedEntity<I::On>>, Error> {
        query::probe(self.pin()?.pinned(), I::INDEX.name(), probe)
    }

    /// The visible rows reachable from `from` over relation `R`, breadth
    /// first, with their depth.
    fn walk<R: WorthRelation>(
        &self,
        from: EntityId,
        direction: WalkDirection,
    ) -> Result<Vec<(usize, EntityId)>, Error> {
        let snapshot = self.pin()?;
        let relation = snapshot
            .pinned()
            .core
            .lowered
            .relation(R::RELATION.name())?;
        Ok(snapshot.pinned().view.walk(relation, direction, from)?)
    }

    /// The visible closure of `roots` over relation `R`.
    fn closure<R: WorthRelation>(
        &self,
        roots: &[EntityId],
        direction: WalkDirection,
    ) -> Result<Vec<(usize, EntityId)>, Error> {
        let snapshot = self.pin()?;
        let relation = snapshot
            .pinned()
            .core
            .lowered
            .relation(R::RELATION.name())?;
        Ok(snapshot.pinned().view.closure(relation, direction, roots)?)
    }

    /// Whether `to` is reachable from `from` over relation `R` through
    /// rows the reader may see.
    fn reaches<R: WorthRelation>(&self, from: EntityId, to: EntityId) -> Result<bool, Error> {
        let snapshot = self.pin()?;
        let relation = snapshot
            .pinned()
            .core
            .lowered
            .relation(R::RELATION.name())?;
        Ok(snapshot.pinned().view.reaches(relation, from, to)?)
    }

    /// The persistent name `entity` holds, if it is visible and named.
    fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        Ok(self.pin()?.pinned().view.name_of(entity)?)
    }

    /// What `name` names now, through splits, merges and retirement.
    fn resolve_name(
        &self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        Ok(self.pin()?.pinned().view.resolve(name, selection)?)
    }

    /// The entity name `bytes` encode, if the reader may see it.
    fn verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
        Ok(self.pin()?.pinned().view.verify_name(bytes)?)
    }
}
