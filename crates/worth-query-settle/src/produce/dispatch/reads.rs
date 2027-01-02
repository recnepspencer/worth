use super::{
    d, Departing, Departure, EntityId, EntityName, EntityRef, NameSelection, Op, PhantomData,
    ProducerDefect, ProducerReads, ProducerStop, ResolvedName, SettledProducer, Source,
    WorthEntity, WorthIndex, WorthNamingScheme, WorthRelation,
};

impl<C> ProducerReads<'_, C> {
    pub fn exists<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<bool, ProducerStop>
    where
        C: d::lowering::ReadsPresence<E>,
    {
        self.ordinary(Op::Presence(E::ROW_NAME), Some(id.id()), |r| r.exists(id))
    }
    pub fn output<P: SettledProducer>(
        &mut self,
        id: impl d::lowering::SubjectRef<P, d::lowering::Producer, Subject = P::Subject>,
    ) -> Result<Option<P::Output>, ProducerStop>
    where
        C: d::lowering::Uses<P>,
    {
        self.ordinary(Op::Output(P::PRODUCER.name()), None, |r| {
            r.output::<P>(id, false)
        })
    }
    pub fn outgoing<R: WorthRelation>(
        &mut self,
        id: EntityRef<R::From>,
    ) -> Result<Vec<EntityRef<R::To>>, ProducerStop>
    where
        C: d::lowering::ReadsOutgoing<R>,
    {
        self.ordinary(Op::Outgoing(R::RELATION.name()), Some(id.id()), |r| {
            r.outgoing::<R>(id)
        })
    }
    pub fn incoming<R: WorthRelation>(
        &mut self,
        id: EntityRef<R::To>,
    ) -> Result<Vec<EntityRef<R::From>>, ProducerStop>
    where
        C: d::lowering::ReadsIncoming<R>,
    {
        self.ordinary(Op::Incoming(R::RELATION.name()), Some(id.id()), |r| {
            r.incoming::<R>(id)
        })
    }
    pub fn probe<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: impl Into<I::Probe>,
    ) -> Result<Vec<EntityRef<I::On>>, ProducerStop>
    where
        C: d::lowering::Probes<I>,
    {
        let probe = probe.into();
        self.call(Op::Probe(I::INDEX.name()), None, |s| {
            let raw = I::lower_probe(probe).map_err(crate::produce::refusal::codec)?;
            match s {
                Source::Ordinary(r) => r.probe::<I>(owner, &raw),
                Source::Path {
                    inputs,
                    reads,
                    visible,
                    ..
                } => inputs.probe::<I>(reads, visible, owner.id(), &raw),
                source @ Source::Pair { .. } => Err(source.refuse(ProducerDefect::Undeclared)),
            }
        })
    }
    pub fn probe_first<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: impl Into<I::Probe>,
    ) -> Result<Option<EntityRef<I::On>>, ProducerStop>
    where
        C: d::lowering::Probes<I>,
    {
        let probe = probe.into();
        self.ordinary(Op::Probe(I::INDEX.name()), None, |r| {
            let raw = I::lower_probe(probe).map_err(crate::produce::refusal::codec)?;
            r.probe_first::<I>(owner, &raw)
        })
    }
    pub fn predecessor<R: WorthRelation, I: WorthIndex<On: WorthEntity>>(
        &mut self,
        id: EntityRef<R::To>,
        probe: impl Into<I::Probe>,
    ) -> Result<Vec<EntityRef<I::On>>, ProducerStop>
    where
        C: d::lowering::ReadsPredecessor<R> + d::lowering::Probes<I>,
    {
        let probe = probe.into();
        self.ordinary(Op::Predecessor(R::RELATION.name()), None, |_| Ok(()))?;
        self.ordinary(Op::Probe(I::INDEX.name()), None, |r| {
            let raw = I::lower_probe(probe).map_err(crate::produce::refusal::codec)?;
            r.predecessor::<R, I>(id, &raw)
        })
    }
    pub fn predecessor_named<R: WorthRelation, E: WorthEntity>(
        &mut self,
        id: EntityRef<R::To>,
        name: EntityName,
    ) -> Result<Option<EntityRef<E>>, ProducerStop>
    where
        C: d::lowering::ReadsPredecessor<R> + d::lowering::ReadsPresence<E>,
    {
        self.ordinary(Op::Predecessor(R::RELATION.name()), None, |r| {
            r.predecessor_named::<R, E>(id, name)
        })
    }
    pub fn dispute_precedence<R: WorthRelation>(
        &mut self,
        a: EntityRef<R::From>,
        b: EntityRef<R::To>,
    ) -> Result<(), ProducerStop>
    where
        C: d::lowering::Disputes<R>,
    {
        self.ordinary(Op::Disputes(R::RELATION.name()), Some(a.id()), |r| {
            r.dispute_precedence::<R>(a, b)
        })
    }
    #[must_use = "an incomplete traversal cannot establish absence"]
    pub fn reaches<R: d::lowering::WorthReach>(
        &mut self,
        a: EntityRef<R::Over>,
        b: EntityRef<R::Over>,
    ) -> Result<bool, ProducerStop>
    where
        C: d::lowering::Reaches<R>,
    {
        self.ordinary(Op::Reaches(R::REACH.name()), None, |r| r.reaches::<R>(a, b))
    }
    pub fn departing<E: d::lowering::EmittedEntity>(
        &mut self,
    ) -> Result<Vec<Departing<E, C>>, ProducerStop>
    where
        C: d::lowering::Departures<E>,
    {
        let failed = self.departures.take().unwrap_or_default();
        self.departures.set(Some(failed.clone()));
        self.ordinary(Op::Departures(E::ROW_NAME), None, |r| {
            r.departing(&Departure {
                allowed: r.inputs.manifest.0.clone(),
                failed,
                set: PhantomData,
            })
        })
    }
    /// The complete membership of this evaluation's own group or component,
    /// ordered by member id.
    pub fn members<G: d::lowering::MemberAddress>(
        &mut self,
        group: &G,
    ) -> Result<Vec<EntityRef<G::Row>>, ProducerStop>
    where
        C: SettledProducer<Subject: d::lowering::WorthSubject<Ref = G>>,
    {
        self.ordinary(Op::Members, None, |r| r.members(group))
    }
    /// One declared fold, whole. The address must name this output's own
    /// disclosure owner.
    pub fn read_reduction<R: d::lowering::WorthReduction>(
        &mut self,
        at: impl d::lowering::ReductionKey<R::Group>,
    ) -> Result<R::Summary, ProducerStop>
    where
        C: d::lowering::ReadsReduction<R>,
    {
        let group = at.into_group_ref();
        self.ordinary(Op::Whole(R::NAME), None, |r| r.read_reduction::<R>(&group))
    }
    /// Resolve exactly the followed field granted by reads(Row::FIELD).
    /// An unset optional field returns `None` and tracks future assignments.
    pub fn followed<E, F, I>(
        &mut self,
        row: EntityRef<E>,
        field: d::lowering::FieldRef<E, F, I>,
    ) -> Result<F::Observation, ProducerStop>
    where
        E: d::lowering::Follows<I>,
        F: d::lowering::FollowField,
        C: d::lowering::ReadsField<E, I>,
    {
        self.ordinary(Op::Field(field.id()), Some(row.id()), |r| {
            r.followed(row, field)
        })
    }

    pub fn name_of<S: WorthNamingScheme>(
        &mut self,
        id: EntityId,
    ) -> Result<Option<EntityName>, ProducerStop>
    where
        C: d::lowering::ReadsNames<S>,
    {
        self.ordinary(Op::Names(S::SCHEME.name()), None, |r| r.name_of::<S>(id))
    }
    pub fn resolve_name<S: WorthNamingScheme>(
        &mut self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, ProducerStop>
    where
        C: d::lowering::ReadsNames<S>,
    {
        self.ordinary(Op::Names(S::SCHEME.name()), None, |r| {
            r.resolve_name::<S>(name, selection)
        })
    }
    pub fn resolve_stored_name<S: WorthNamingScheme>(
        &mut self,
        name: [u8; 32],
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, ProducerStop>
    where
        C: d::lowering::ReadsNames<S>,
    {
        self.ordinary(Op::Names(S::SCHEME.name()), None, |r| {
            r.resolve_stored_name::<S>(name, selection)
        })
    }
    pub fn resolve_side<
        S: d::lowering::SplitsWith<D, Target: WorthEntity>,
        D: d::lowering::WorthNameDiscriminator<Role = S::Role>,
    >(
        &mut self,
        name: EntityName,
        role: S::Role,
        side: &D,
    ) -> Result<ResolvedName<EntityId>, ProducerStop>
    where
        C: d::lowering::ReadsNames<S>,
    {
        self.ordinary(Op::Names(S::SCHEME.name()), None, |r| {
            r.resolve_side::<S, D>(name, role, side)
        })
    }
}
