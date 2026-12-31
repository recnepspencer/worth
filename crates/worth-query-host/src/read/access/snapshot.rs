use super::*;

impl<P> PinnedSnapshot<P> {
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
        super::super::PinnedCore::verdict::<W>(self.inner.produced::<W>(id, group, |_| {}))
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
