use super::{
    codec, entities, EntityRef, Evaluation, ProducerDefect, ProducerStop, RawIndexProbe, Read,
    WorthEntity, WorthIndex, WorthRelation,
};

impl<'p, 'r, 'g> Evaluation<'p, 'r, 'g> {
    /// Probe a declared child index within this subject's disclosure owner.
    /// A ranked reader sees earlier stages through its own rank, and its own
    /// stage only for strictly lower ranks. Interval and spatial hits sort by
    /// rank then id. Ties at the nearest key sort by id.
    /// For `spatial(partition; area)`, use `IndexProbe::overlapping_in` to
    /// select a key within this owner. Even misses track that key and extent.
    pub(in crate::produce) fn probe<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: &RawIndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, ProducerStop> {
        let p = self.predicate::<I>(probe)?;
        entities(
            self.reads
                .borrow_mut()
                .probe_owned(owner.id(), p.aspect(), p.into_query())?,
        )
    }

    /// Probe all stages of strictly earlier ranks in this partition.
    /// Footprints predict dependencies. Use `predecessor` to
    /// restrict results to a single directly linked subject.
    pub(in crate::produce) fn prefix<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: &RawIndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, ProducerStop> {
        let p = self.predicate::<I>(probe)?;
        entities(
            self.reads
                .borrow_mut()
                .probe_earlier(owner.id(), p.aspect(), p.into_query())?,
        )
    }

    /// Read the settled emissions of a direct, strictly earlier input.
    /// The authored acyclic relation points from dependent to predecessor.
    pub(in crate::produce) fn predecessor<R: WorthRelation, I: WorthIndex<On: WorthEntity>>(
        &mut self,
        predecessor: EntityRef<R::To>,
        probe: &RawIndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, ProducerStop> {
        let kind = self.dependency::<R>(Read::Predecessor(&R::RELATION))?;
        let p = self.predicate::<I>(probe)?;
        entities(self.reads.borrow_mut().probe_predecessor(
            kind,
            predecessor.id(),
            p.aspect(),
            p.into_query(),
        )?)
    }

    /// The current holder of an exact name among that predecessor's emissions.
    pub(in crate::produce) fn predecessor_named<R: WorthRelation, E: WorthEntity>(
        &mut self,
        predecessor: EntityRef<R::To>,
        name: worth_relational::EntityName,
    ) -> Result<Option<EntityRef<E>>, ProducerStop> {
        let kind = self.dependency::<R>(Read::Predecessor(&R::RELATION))?;
        if !self.declares::<E>() || !self.inputs.layouts.contains_key(&E::ENTITY.table()) {
            return Err(ProducerDefect::Undeclared.into());
        }
        self.reads
            .borrow_mut()
            .predecessor_named(kind, predecessor.id(), E::ENTITY.table(), name)?
            .map(|id| Ok(EntityRef::new(id).map_err(codec)?))
            .transpose()
    }
    pub(super) fn admit_relation<R: WorthRelation>(
        &self,
        operation: Read,
    ) -> Result<(), ProducerStop> {
        if !crate::kernel::graph_admitted(
            self.inputs.relations.contains(&operation),
            R::RELATION.matches_endpoints::<R>(),
        ) {
            return Err(ProducerDefect::Undeclared.into());
        }
        Ok(())
    }

    pub(super) fn dependency<R: WorthRelation>(
        &self,
        operation: Read,
    ) -> Result<u32, ProducerStop> {
        self.admit_relation::<R>(operation)?;
        if !self.declares::<R::To>() || !self.inputs.layouts.contains_key(&R::To::ENTITY.table()) {
            return Err(ProducerDefect::Undeclared.into());
        }
        Ok(R::RELATION.kind().get())
    }

    /// Lowest id at the nearest visible ordered key. Tracks empty gaps.
    pub(in crate::produce) fn probe_first<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        owner: EntityRef<impl WorthEntity>,
        probe: &RawIndexProbe,
    ) -> Result<Option<EntityRef<I::On>>, ProducerStop> {
        let p = self.predicate::<I>(probe)?;
        self.reads
            .borrow_mut()
            .probe_owned_first(owner.id(), p.aspect(), p.into_query())?
            .map(|id| Ok(EntityRef::new(id).map_err(codec)?))
            .transpose()
    }

    pub(super) fn predicate<I: WorthIndex<On: WorthEntity>>(
        &mut self,
        probe: &RawIndexProbe,
    ) -> Result<crate::schema::Predicate, ProducerStop> {
        let name = I::INDEX.name();
        let index = self.inputs.indexes.get(name).filter(|(decl, index)| {
            *decl == I::INDEX
                && index.table() == I::On::ENTITY.table()
                && self.declares::<I::On>()
                && decl.labels_declared(I::On::ENTITY.field_decls(), self.inputs.labels)
        });
        let (_, index) = index.ok_or(ProducerDefect::Undeclared)?;
        let predicate = index.predicate(name, probe);
        Ok(predicate.map_err(codec)?)
    }
}
