//! Operator provenance, compute, fold, history, and disclosure extensions on
//! [`PinnedSnapshot`].

use worth_exec::{CancellationSource, CancellationToken, ExecutionBudget};
use worth_id::{CommitId, EntityId};
use worth_query_decl::lowering::{
    Declares, Entity, FamilyAnswer, FamilyPart, FieldId, FieldRef, FieldType, Fold, FoldSubject,
    Naming, PartKey, Producer, ProgramScope, ReaderFold, ReleasedFold, Whole, WorthEntity,
    WorthFold, WorthNamingScheme, WorthRecipe,
};
use worth_query_decl::{EntityRef, NamedRef};
use worth_query_host::{Error, Home, PinnedSnapshot, Walk};
use worth_query_runtime::{
    commit_log_page, CommitLogPage, CommitRecord, DisclosureFingerprint, FieldRevision,
    ProducerStats, RuntimeComputeOps, RuntimeHome, RuntimeSnapshot, WalkRelation,
};
use worth_relational::{CausalBudget, ClassOwner, DerivedCauseTree, FieldMerge, ImpactReport};

use crate::{JobContext, ManagedComputeJob};

/// Operator provenance, compute, fold, history, and disclosure extensions on [`PinnedSnapshot`].
// v2-guard: law-trait
pub trait PinnedSnapshotOpsExt<P> {
    fn why_changed<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        limit: usize,
    ) -> Result<Vec<FieldRevision<T>>, Error>
    where
        P: Declares<Entity, E>;

    fn why_merged<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<FieldMerge>, Error>
    where
        P: Declares<Entity, E>;

    fn why_derived<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<Option<DerivedCauseTree<FieldId>>, Error>
    where
        P: Declares<Entity, E>;

    fn impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<ImpactReport<FieldId>, Error>
    where
        P: Declares<Entity, E>;

    fn impact_many(
        &self,
        seeds: &[(EntityId, FieldId)],
        budget: CausalBudget,
    ) -> Result<Vec<ImpactReport<FieldId>>, Error>;

    fn question_stats<W: WorthRecipe>(
        &self,
        home: &Home<P>,
        question: Option<&W::Question>,
    ) -> Result<ProducerStats, Error>
    where
        P: ProgramScope + Declares<Producer, W>;

    fn aspects_read(&self) -> Result<u64, Error>;
    /// Physical reverse postings visited and full table scans on this pin.
    fn lookup_work(&self) -> Result<(u64, u64), Error>;
    fn rows_projected(&self) -> u64;

    fn commit_log(&self, after: Option<CommitId>, limit: usize) -> Result<CommitLogPage, Error>;
    fn commit_info(&self) -> Result<Option<CommitRecord>, Error>;
    fn tag(&self, slot: u32) -> Result<Option<CommitId>, Error>;
    fn lease(&self, subject: EntityId) -> Result<Option<worth_relational::LeaseState>, Error>;

    fn component<E: WorthEntity>(
        &self,
        from: EntityRef<E>,
        relations: &[WalkRelation<P, E>],
        rows: usize,
        edges: usize,
    ) -> Result<Walk<E>, Error>
    where
        P: Declares<Entity, E>;

    fn named<S: WorthNamingScheme<Target: WorthEntity>>(
        &self,
        row: EntityRef<S::Target>,
    ) -> Result<NamedRef<S>, Error>
    where
        P: Declares<Naming, S> + Declares<Entity, S::Target>;

    fn released_fold<F: WorthFold<Audience = ReleasedFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Option<F::Summary>, Error>
    where
        P: Declares<Fold, F>;

    fn fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Whole<F::Summary>, Error>
    where
        P: Declares<Fold, F>;

    fn compute_job(
        &self,
        budget: ExecutionBudget,
        stop: CancellationToken,
    ) -> Result<ManagedComputeJob<P>, Error>;

    fn with_job<R>(
        &self,
        run: impl FnOnce(&JobContext<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error>;

    fn disclosure_fingerprint(&self) -> Result<DisclosureFingerprint, Error>;
    fn has_unrestricted_read_disclosure(&self) -> Result<bool, Error>;
    fn class_owner(&self, entity: EntityId) -> Result<ClassOwner, Error>;
    fn answer_family<A: FamilyAnswer>(
        &self,
        row: EntityRef<A>,
    ) -> Result<Option<(bool, worth_value::RawBytes)>, Error>
    where
        P: Declares<Entity, A>;
    fn part_ref<C: FamilyPart>(
        &self,
        owner: EntityRef<C::Owner>,
        key: <C as FamilyPart>::Key,
    ) -> Result<EntityRef<C>, Error>
    where
        P: Declares<Entity, C>;
}

impl<P> PinnedSnapshotOpsExt<P> for PinnedSnapshot<P> {
    fn why_changed<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        limit: usize,
    ) -> Result<Vec<FieldRevision<T>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.runtime_pinned()?
            .revisions(entity.id(), field.id(), limit)
    }

    fn why_merged<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<FieldMerge>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.runtime_pinned()?.field_merge(entity.id(), field.id())
    }

    fn why_derived<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<Option<DerivedCauseTree<FieldId>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.runtime_why_derived(entity, field, budget)
    }

    fn impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<ImpactReport<FieldId>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.runtime_impact(entity, field, budget)
    }

    fn impact_many(
        &self,
        seeds: &[(EntityId, FieldId)],
        budget: CausalBudget,
    ) -> Result<Vec<ImpactReport<FieldId>>, Error> {
        self.runtime_impact_many(seeds, budget)
    }

    fn question_stats<W: WorthRecipe>(
        &self,
        home: &Home<P>,
        question: Option<&W::Question>,
    ) -> Result<ProducerStats, Error>
    where
        P: ProgramScope + Declares<Producer, W>,
    {
        let core = <Home<P> as RuntimeHome<P>>::runtime_core(home);
        self.runtime_question_stats::<W>(core, question)
    }

    fn aspects_read(&self) -> Result<u64, Error> {
        self.runtime_aspects_read()
    }

    fn lookup_work(&self) -> Result<(u64, u64), Error> {
        self.runtime_lookup_work()
    }
    fn rows_projected(&self) -> u64 {
        self.runtime_rows_projected()
    }

    fn commit_log(&self, after: Option<CommitId>, limit: usize) -> Result<CommitLogPage, Error> {
        self.runtime_pinned()?
            .read(|view| Ok(commit_log_page(view, after, limit)?))
    }

    fn commit_info(&self) -> Result<Option<CommitRecord>, Error> {
        self.runtime_pinned()?
            .read(|view| Ok(view.commit_meta()?.map(CommitRecord::of)))
    }

    fn tag(&self, slot: u32) -> Result<Option<CommitId>, Error> {
        self.runtime_pinned()?
            .read(|view| Ok(view.branch_tag(slot)?))
    }

    fn lease(&self, subject: EntityId) -> Result<Option<worth_relational::LeaseState>, Error> {
        let pinned = self.runtime_pinned()?;
        let fenced = pinned
            .core
            .open_view(self.branch(), pinned.reader, Some(self.commit()))?;
        let fence = worth_home::ReleaseFence::Across(&fenced.view, worth_relational::MAIN);
        pinned
            .core
            .release_after(fence, None, || Ok(fenced.view.lease(subject)?))
    }

    fn component<E: WorthEntity>(
        &self,
        from: EntityRef<E>,
        relations: &[WalkRelation<P, E>],
        rows: usize,
        edges: usize,
    ) -> Result<Walk<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.runtime_component(from, relations, rows, edges)
    }

    fn named<S: WorthNamingScheme<Target: WorthEntity>>(
        &self,
        row: EntityRef<S::Target>,
    ) -> Result<NamedRef<S>, Error>
    where
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
    {
        self.runtime_named::<S>(row)
    }

    fn released_fold<F: WorthFold<Audience = ReleasedFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Option<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        self.runtime_released_fold::<F>(root)
    }

    fn fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<Whole<F::Summary>, Error>
    where
        P: Declares<Fold, F>,
    {
        self.with_job(|job| job.fold::<F>(root))
    }

    fn compute_job(
        &self,
        budget: ExecutionBudget,
        stop: CancellationToken,
    ) -> Result<ManagedComputeJob<P>, Error> {
        ManagedComputeJob::open(self, budget, stop)
    }

    fn with_job<R>(
        &self,
        run: impl FnOnce(&JobContext<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let core = self.runtime_core_ref()?;
        let budget = core.execution_profile().managed_jobs;
        let job = ManagedComputeJob::open(self, budget, CancellationSource::new().token())?;
        Ok(job.run(|ctx| run(ctx))?.0)
    }

    fn disclosure_fingerprint(&self) -> Result<DisclosureFingerprint, Error> {
        self.runtime_disclosure_fingerprint()
    }

    fn has_unrestricted_read_disclosure(&self) -> Result<bool, Error> {
        self.runtime_has_unrestricted_read_disclosure()
    }

    fn class_owner(&self, entity: EntityId) -> Result<ClassOwner, Error> {
        self.runtime_class_owner(entity)
    }

    fn answer_family<A: FamilyAnswer>(
        &self,
        row: EntityRef<A>,
    ) -> Result<Option<(bool, worth_value::RawBytes)>, Error>
    where
        P: Declares<Entity, A>,
    {
        self.runtime_answer_family(row)
    }

    fn part_ref<C: FamilyPart>(
        &self,
        owner: EntityRef<C::Owner>,
        key: <C as FamilyPart>::Key,
    ) -> Result<EntityRef<C>, Error>
    where
        P: Declares<Entity, C>,
    {
        let key = key.coordinate().to_le_bytes();
        let id = worth_relational::part_row(C::ENTITY.table(), owner.id(), &key);
        Ok(EntityRef::new(id)?)
    }
}
