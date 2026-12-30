//! The typed reads of a pinned snapshot (DX-027): each answered from the
//! one immutable commit it pinned and disclosed to one principal.

use worth_authz::DisclosedField;
use worth_id::{EntityId, Stamp};
use worth_query_decl::{
    decode_atomic, AllOpen, Declares, Entity, EntityRef, Index, Naming, Producer, Query, Record,
    SplitsWith, WorthAspect, WorthEntity, WorthIndex, WorthNameDiscriminator, WorthNameRole,
    WorthProducer, WorthQuery,
};
use worth_relational::{EntityName, NameSelection, ResolvedName};

use super::PinnedSnapshot;
use crate::disclose::{self, disclose_rows, record_slots, DisclosedEntity, IndexProbe};
use crate::query::{self, Cursor, QueryCall, QueryPage, Ranked, Window};
use crate::{Error, LeaseState, PrincipalId};

impl<P> PinnedSnapshot<P> {
    /// The current Home lease of a subject visible at MAIN's head.
    /// The reader must still be able to enter both the pinned branch
    /// and MAIN. A branch pin never rewinds Home state.
    pub fn lease(&self, subject: PrincipalId) -> Result<Option<LeaseState>, Error> {
        let pinned = self.pinned()?;
        let fenced = pinned
            .core
            .open_view(self.branch(), pinned.reader, Some(self.commit()))?;
        let fence = worth_home::ReleaseFence::Across(&fenced.view, crate::MAIN);
        (pinned.core).release_after(fence, None, || Ok(fenced.view.lease(subject)?))
    }

    /// The full row, or `None` if absent or invisible. For entities with
    /// restricted fields, use [`Self::view`].
    pub fn get<E: AllOpen>(&self, id: EntityRef<E>) -> Result<Option<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.with_row(id, |row| row.map(|row| row.decode()).transpose())
    }

    /// The full row, or [`Error::NotFound`] if absent or invisible.
    pub fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<Entity, E>,
    {
        self.get(id)?.ok_or(Error::NotFound(id.id()))
    }

    /// Row `id` as the reader observes it: its [`WorthEntity::View`], where
    /// each field the reader may be refused says so in its type.
    /// [`Error::NotFound`] when it does not exist or is invisible to the
    /// reader.
    pub fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<Entity, E>,
    {
        self.with_row(id, |row| row.ok_or(Error::NotFound(id.id()))?.view())
    }

    /// Row `id` field by field as disclosed.
    pub(crate) fn with_row<E: WorthEntity, T>(
        &self,
        id: EntityRef<E>,
        mut read: impl FnMut(Option<DisclosedEntity<E>>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let pinned = self.pinned()?;
        let layout = pinned.core.lowered.layout(E::ENTITY.table())?;
        pinned.read(|view| {
            read(
                disclose_rows(view, layout, &[id.id()])?
                    .pop()
                    .map(|(row, slots)| DisclosedEntity::new(row.entity(), slots)),
            )
        })
    }

    /// Whether row `id` exists and is visible to the reader.
    pub fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error>
    where
        P: Declares<Entity, E>,
    {
        self.pinned()?.read(|view| Ok(view.exists(id.id())?))
    }

    /// The newest stamp of row `id`, for an action's
    /// [`crate::Draft::expect_stamp`]; `None`
    /// when it is absent or invisible.
    pub fn stamp<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<Stamp>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.pinned()?.read(|view| Ok(view.stamp(id.id())?))
    }

    /// Aspect record `R` of row `entity` as the reader observes it; `None`
    /// when the row holds no such aspect, [`Error::NotFound`] when the row
    /// does not exist or is invisible to the reader.
    pub fn aspect<R: WorthAspect>(
        &self,
        entity: EntityRef<R::Of>,
    ) -> Result<Option<DisclosedEntity<R>>, Error>
    where
        P: Declares<Record, R>,
    {
        let pinned = self.pinned()?;
        pinned.read(|view| {
            if !view.exists(entity.id())? {
                return Err(Error::NotFound(entity.id()));
            }
            let aspect = pinned.core.lowered.aspect(R::ROW_NAME)?;
            Ok(view
                .get(entity.id(), aspect.aspect)?
                .map(|row| DisclosedEntity::new(entity.id(), record_slots(aspect.fields, &row))))
        })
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
        P: Declares<Producer, W> + Declares<Entity, E>,
    {
        let pinned = self.pinned()?;
        pinned.read(
            |view| match read_output(pinned, view, entity.id(), W::NAME)? {
                Some(value) => Ok(Some(decode_atomic(&value)?)),
                None => Ok(None),
            },
        )
    }

    /// The first page of declared query `Q`.
    pub fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        let call = QueryCall::of(&self.pinned()?.core, query, Window::First)?;
        query::run(self.pinned()?, call)
    }

    /// Return all disclosed matches in query order under one release fence.
    pub fn query_all<Q: WorthQuery>(&self, query: Q) -> Result<Vec<DisclosedEntity<Q::From>>, Error>
    where
        P: Declares<Query, Q>,
    {
        let pinned = self.pinned()?;
        let call = QueryCall::of(&pinned.core, query, Window::All)?;
        query::run(pinned, call).map(QueryPage::into_rows)
    }

    /// The page of `query` after `cursor`, disclosed afresh: a grant
    /// revoked since the previous page already applies.
    pub fn query_after<Q: WorthQuery>(
        &self,
        query: Q,
        cursor: &Cursor,
    ) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        let call = QueryCall::of(&self.pinned()?.core, query, Window::After(cursor))?;
        query::run(self.pinned()?, call)
    }

    /// A smaller page in the declared order, capped at the query's page size.
    pub fn query_limited<Q: WorthQuery>(
        &self,
        query: Q,
        after: Option<&Cursor>,
        limit: std::num::NonZeroUsize,
    ) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        let pinned = self.pinned()?;
        let window = after.map_or(Window::First, Window::After);
        let mut call = QueryCall::of(&pinned.core, query, window)?;
        call.limit = Some(limit);
        query::run(pinned, call)
    }

    /// The `limit` best rows of BM25 index `I` for `terms`.
    pub fn search<I: WorthIndex<On: WorthEntity>>(
        &self,
        terms: &[&str],
        limit: usize,
    ) -> Result<Vec<Ranked<I::On>>, Error>
    where
        P: Declares<Index, I>,
    {
        query::search(self.pinned()?, I::INDEX.name(), terms, limit)
    }

    /// The disclosed rows that index `I` answers for `probe`, in entity order.
    pub fn probe<I: WorthIndex<On: WorthEntity>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        P: Declares<Index, I>,
    {
        disclose::probe(self.pinned()?, I::INDEX.name(), probe, None)
    }

    /// The persistent name `entity` holds, if it is visible and named.
    pub fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        self.pinned()?.read(|view| Ok(view.name_of(entity)?))
    }

    /// What `name` names now, through splits, merges and retirement.
    pub fn resolve_name(
        &self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        self.pinned()?
            .read(|view| Ok(view.resolve(name, selection)?))
    }

    /// Select a direct child by its role and complete typed label, then
    /// resolve only that child's lineage. Reusing a label on another
    /// branch of the split cannot change this selection.
    pub fn resolve_side<S, D>(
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
        let lowered = &self.pinned()?.core.lowered;
        let scheme = lowered.typed_scheme::<S>()?;
        let label: worth_relational::SplitLabel =
            lowered.schema.split_label(scheme, role.tag(), side)?;
        self.resolve_name(name, NameSelection::TypedSide(&label))
    }

    /// The entity name `bytes` encode, if the reader may see it.
    pub fn verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
        self.pinned()?.read(|view| Ok(view.verify_name(bytes)?))
    }
}

fn read_output(
    pinned: &disclose::Pinned,
    view: &worth_relational::ReadView,
    entity: EntityId,
    name: &'static str,
) -> Result<Option<worth_value::Value>, Error> {
    let (table, aspect) = pinned.core.lowered.produced(name)?;
    if table != entity.table() {
        return Err(Error::unsupported(
            name,
            "the producer settles over the rows of another entity",
        ));
    }
    if !view.exists(entity)? {
        return Err(Error::NotFound(entity));
    }
    let Some(row) = view.get(entity, aspect)? else {
        return Ok(None);
    };
    match row.field(0) {
        Some(DisclosedField::Value(value)) => Ok(Some(value.clone())),
        Some(_) => Err(Error::Withheld { field: name }),
        None => Ok(None),
    }
}
