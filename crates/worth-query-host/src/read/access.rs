//! The typed reads of a pinned snapshot (DX-027): each answered from the
//! one immutable commit it pinned and disclosed to one principal.

use worth_authz::DisclosedField;
use worth_id::{EntityId, Stamp};
use worth_query_decl::{
    decode_atomic, AllOpen, CheckVerdict, Declares, Entity, EntityRef, Index, IndexProbe, Naming,
    Producer, Query, Record, SplitsWith, WorthAspect, WorthCheck, WorthEntity, WorthIndex,
    WorthNameDiscriminator, WorthNameRole, WorthProducer, WorthQuery,
};
use worth_relational::{EntityName, NameSelection, ResolvedName};

use super::PinnedSnapshot;
use crate::disclose::{self, disclose_rows, record_slots, DisclosedEntity};
use crate::query::{self, Cursor, QueryCall, QueryPage, Ranked, Window};
use crate::{Error, LeaseState, Stop};

impl<P> PinnedSnapshot<P> {
    /// The current Home lease of a subject visible at MAIN's head.
    /// The reader must still be able to enter both the pinned branch
    /// and MAIN. A branch pin never rewinds Home state.
    #[inline]
    pub fn lease(&self, subject: EntityId) -> Result<Option<LeaseState>, Error> {
        self.inner.read_across_main(|view| Ok(view.lease(subject)?))
    }

    /// The full row, or `None` if absent or invisible. For entities with
    /// restricted fields, use [`Self::view`].
    #[inline]
    pub fn get<E: AllOpen>(&self, id: EntityRef<E>) -> Result<Option<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.get::<E>(id)
    }

    /// The full row, or [`Error::NotFound`] if absent or invisible.
    #[inline]
    pub fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.row::<E>(id)
    }

    /// Row `id` as the reader observes it: its [`WorthEntity::View`], where
    /// each field the reader may be refused says so in its type.
    /// [`Error::NotFound`] when it does not exist or is invisible to the
    /// reader.
    #[inline]
    pub fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.view::<E>(id)
    }

    /// Whether row `id` exists and is visible to the reader.
    #[inline]
    pub fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.exists::<E>(id)
    }

    /// The newest stamp of row `id`, for an action's
    /// [`crate::Draft::expect_stamp`]; `None`
    /// when it is absent or invisible.
    #[inline]
    pub fn stamp<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<Stamp>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.stamp::<E>(id)
    }

    /// Aspect record `R` of row `entity` as the reader observes it; `None`
    /// when the row holds no such aspect, [`Error::NotFound`] when the row
    /// does not exist or is invisible to the reader.
    #[inline]
    pub fn aspect<R: WorthAspect>(
        &self,
        entity: EntityRef<R::Of>,
    ) -> Result<Option<DisclosedEntity<R>>, Error>
    where
        P: Declares<Record, R>,
    {
        self.inner.aspect::<R>(entity)
    }

    /// Resolve a mobile member's component in the selected, disclosed head.
    pub fn component_of<C: worth_query_decl::WorthComponents>(
        &self,
        member: EntityRef<C::Member>,
    ) -> Result<Option<worth_query_decl::ComponentRef<C>>, Error>
    where
        P: Declares<Entity, C::Member>,
    {
        self.inner.component_of::<C>(member)
    }

    /// Required producer `W`'s output on row `entity`, settled in the
    /// commit the snapshot pinned; `None` before it first settles there.
    /// [`Error::NotFound`] when the row does not exist or is invisible to
    /// the reader, [`Error::Withheld`] when the output reads a field the
    /// reader may not observe.
    #[inline]
    pub fn produced<W: WorthProducer>(
        &self,
        entity: impl worth_query_decl::SubjectRef<P>,
    ) -> Result<Option<W::Output>, Error>
    where
        P: Declares<Producer, W>,
    {
        let (id, group) = entity.subject()?;
        self.inner.produced::<W>(id, group, |_| {})
    }

    /// What required check `W` concluded about its own `subject`. Only a
    /// proof this reader may see is [`CheckVerdict::Pass`]: a check that has
    /// not settled there, or whose answer is withheld, is
    /// [`CheckVerdict::NotRun`], and one whose read was itself stopped is
    /// [`CheckVerdict::Stopped`]. [`Error::NotFound`] when the subject's row
    /// does not exist or is invisible to the reader.
    #[inline]
    pub fn check<W: WorthCheck>(
        &self,
        subject: impl worth_query_decl::SubjectRef<P, Subject = W::Subject>,
    ) -> Result<CheckVerdict, Error>
    where
        P: Declares<Producer, W>,
    {
        let (id, group) = subject.subject()?;
        super::PinnedCore::verdict::<W>(self.inner.produced::<W>(id, group, |_| {}))
    }

    /// The first page of declared query `Q`.
    #[inline]
    pub fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.inner.query::<Q>(query)
    }

    /// Return all disclosed matches in query order under one release fence.
    #[inline]
    pub fn query_all<Q: WorthQuery>(&self, query: Q) -> Result<Vec<DisclosedEntity<Q::From>>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.inner.query_all::<Q>(query)
    }

    /// The page of `query` after `cursor`, disclosed afresh: a grant
    /// revoked since the previous page already applies.
    #[inline]
    pub fn query_after<Q: WorthQuery>(
        &self,
        query: Q,
        cursor: &Cursor,
    ) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.inner.query_after::<Q>(query, cursor)
    }

    /// A smaller page in the declared order, capped at the query's page size.
    #[inline]
    pub fn query_limited<Q: WorthQuery>(
        &self,
        query: Q,
        after: Option<&Cursor>,
        limit: std::num::NonZeroUsize,
    ) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.inner.query_limited::<Q>(query, after, limit)
    }

    /// The `limit` best rows of BM25 index `I` for `terms`.
    #[inline]
    pub fn search<I: WorthIndex<On: WorthEntity>>(
        &self,
        terms: &[&str],
        limit: usize,
    ) -> Result<Vec<Ranked<I::On>>, Error>
    where
        P: Declares<Index, I>,
    {
        self.inner.search::<I>(terms, limit)
    }

    /// The disclosed rows that index `I` answers for `probe`, in entity order.
    #[inline]
    pub fn probe<I: WorthIndex<On: WorthEntity>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        P: Declares<Index, I>,
    {
        self.inner.probe::<I>(probe)
    }

    /// The persistent name `entity` holds, if it is visible and named.
    #[inline]
    pub fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        self.inner.name_of(entity)
    }

    /// What `name` names now, through splits, merges and retirement.
    #[inline]
    pub fn resolve_name(
        &self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        self.inner.resolve_name(name, selection)
    }

    /// Select a direct child by its role and complete typed label, then
    /// resolve only that child's lineage. Reusing a label on another
    /// branch of the split cannot change this selection.
    #[inline]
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
        self.inner.resolve_side::<S, D>(name, role, side)
    }

    /// The entity name `bytes` encode, if the reader may see it.
    #[inline]
    pub fn verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
        self.inner.verify_name(bytes)
    }
}

impl crate::read::PinnedCore {
    fn read_across_main<T>(
        &self,
        read: impl FnOnce(&worth_relational::ReadView) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let pinned = self.pinned()?;
        let fenced = pinned
            .core
            .open_view(self.branch(), pinned.reader, Some(self.commit()))?;
        let fence = worth_home::ReleaseFence::Across(&fenced.view, crate::MAIN);
        (pinned.core).release_after(fence, None, || read(&fenced.view))
    }

    pub(super) fn get<E: AllOpen>(&self, id: EntityRef<E>) -> Result<Option<E>, Error> {
        self.with_row(id, |row| row.map(|row| row.decode()).transpose())
    }

    pub(super) fn row<E: AllOpen>(&self, id: EntityRef<E>) -> Result<E, Error> {
        self.get(id)?.ok_or(Error::NotFound(id.id()))
    }

    pub(crate) fn view<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error> {
        self.with_row(id, |row| row.ok_or(Error::NotFound(id.id()))?.view())
    }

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

    pub(super) fn exists<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<bool, Error> {
        self.pinned()?.read(|view| Ok(view.exists(id.id())?))
    }

    pub(super) fn stamp<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<Option<Stamp>, Error> {
        self.pinned()?.read(|view| Ok(view.stamp(id.id())?))
    }

    pub(super) fn aspect<R: WorthAspect>(
        &self,
        entity: EntityRef<R::Of>,
    ) -> Result<Option<DisclosedEntity<R>>, Error> {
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

    pub(super) fn component_of<C: worth_query_decl::WorthComponents>(
        &self,
        member: EntityRef<C::Member>,
    ) -> Result<Option<worth_query_decl::ComponentRef<C>>, Error> {
        let pinned = self.pinned()?;
        let table = *pinned
            .core
            .lowered
            .groups
            .get(&std::any::TypeId::of::<C>())
            .ok_or(Error::Undeclared { name: C::NAME })?;
        pinned.read(|view| {
            view.component_of(table, member.id())?
                .map(|(owner, label)| {
                    Ok(C::bind(owner, &[worth_query_decl::Value::Entity(label)])?)
                })
                .transpose()
        })
    }

    pub(super) fn produced<W: WorthProducer>(
        &self,
        id: EntityId,
        group: Option<(std::any::TypeId, Vec<worth_value::Value>)>,
        observe: impl Fn(EntityId),
    ) -> Result<Option<W::Output>, Error> {
        let pinned = self.pinned()?;
        pinned.read(|view| {
            let subject = if let Some((subject_type, key)) = &group {
                if !view.exists(id)? {
                    return Err(Error::NotFound(id));
                }
                let table =
                    *pinned
                        .core
                        .lowered
                        .groups
                        .get(subject_type)
                        .ok_or(Error::unsupported(
                            W::PRODUCER.name(),
                            "unregistered group subject",
                        ))?;
                if pinned.core.lowered.produced(W::PRODUCER.name())?.0 != table {
                    return Err(Error::unsupported(
                        W::PRODUCER.name(),
                        "different group subject",
                    ));
                }
                let Some(subject) = view.group_subject(table, id, key.clone())? else {
                    return Ok(None);
                };
                subject
            } else {
                id
            };
            observe(subject);
            read_output(pinned, view, subject, W::PRODUCER.name())?
                .map(|v| decode_atomic(&v).map_err(Error::from))
                .transpose()
        })
    }

    pub(super) fn verdict<W: WorthCheck>(
        result: Result<Option<W::Output>, Error>,
    ) -> Result<CheckVerdict, Error> {
        match result {
            Ok(verdict) => Ok(CheckVerdict::from_disclosed(verdict.as_ref())),
            Err(Error::Withheld { .. }) => Ok(CheckVerdict::NotRun),
            Err(error) if matches!(error.interruption(), Some(Stop::Execution(_))) => {
                Ok(CheckVerdict::Stopped)
            }
            Err(error) => Err(error),
        }
    }

    pub(super) fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error> {
        let call = QueryCall::of(&self.pinned()?.core, query, Window::First)?;
        query::run(self.pinned()?, call)
    }

    pub(super) fn query_all<Q: WorthQuery>(
        &self,
        query: Q,
    ) -> Result<Vec<DisclosedEntity<Q::From>>, Error> {
        let pinned = self.pinned()?;
        let call = QueryCall::of(&pinned.core, query, Window::All)?;
        query::run(pinned, call).map(QueryPage::into_rows)
    }

    pub(super) fn query_after<Q: WorthQuery>(
        &self,
        query: Q,
        cursor: &Cursor,
    ) -> Result<QueryPage<Q::From>, Error> {
        let call = QueryCall::of(&self.pinned()?.core, query, Window::After(cursor))?;
        query::run(self.pinned()?, call)
    }

    pub(super) fn query_limited<Q: WorthQuery>(
        &self,
        query: Q,
        after: Option<&Cursor>,
        limit: std::num::NonZeroUsize,
    ) -> Result<QueryPage<Q::From>, Error> {
        let pinned = self.pinned()?;
        let window = after.map_or(Window::First, Window::After);
        let mut call = QueryCall::of(&pinned.core, query, window)?;
        call.limit = Some(limit);
        query::run(pinned, call)
    }

    pub(super) fn search<I: WorthIndex<On: WorthEntity>>(
        &self,
        terms: &[&str],
        limit: usize,
    ) -> Result<Vec<Ranked<I::On>>, Error> {
        query::search(self.pinned()?, I::INDEX.name(), terms, limit)
    }

    pub(super) fn probe<I: WorthIndex<On: WorthEntity>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error> {
        disclose::probe(self.pinned()?, I::INDEX.name(), probe, None)
    }

    pub(super) fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        self.pinned()?.read(|view| Ok(view.name_of(entity)?))
    }

    pub(super) fn resolve_name(
        &self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        self.pinned()?
            .read(|view| Ok(view.resolve(name, selection)?))
    }

    pub(super) fn resolve_side<S, D>(
        &self,
        name: EntityName,
        role: S::Role,
        side: &D,
    ) -> Result<ResolvedName<EntityId>, Error>
    where
        S: SplitsWith<D>,
        S::Target: WorthEntity,
        D: WorthNameDiscriminator<Role = S::Role>,
    {
        let lowered = &self.pinned()?.core.lowered;
        let scheme = lowered.typed_scheme::<S>()?;
        let label: worth_relational::SplitLabel =
            lowered.schema.split_label(scheme, role.tag(), side)?;
        self.resolve_name(name, NameSelection::TypedSide(&label))
    }

    pub(super) fn verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
        self.pinned()?.read(|view| Ok(view.verify_name(bytes)?))
    }
}

pub(super) fn read_output(
    pinned: &crate::home::Pinned,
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
