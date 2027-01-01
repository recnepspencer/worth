//! Runtime trait implementations connecting `worth-query-host` to
//! `worth-query-open` and `worth-query-ops` through `worth-query-runtime`.
//! None of these traits are exported by `worth-query-host`.

mod compute;
mod draft;
mod draft_ops;
mod ops;
mod ops_live;
mod read;
mod read_confined;

use std::sync::{Arc, OnceLock};

use worth_authz::Ability;
use worth_home::Occurrence;
use worth_id::{BranchId, CommitId, EntityId};
use worth_query_decl::lowering::{
    Action, ActionDecl, Approves, Declares, Entity, FieldId, FieldRef, FieldType, Latest, Producer,
    ProducerDecl, ProgramScope, QuestionSpec, Record, WorthAction, WorthEntity, WorthRecord,
};
use worth_query_decl::{EntityRef, WorthProgram};
use worth_query_runtime::{
    CaseCallback, CaseProducer, CommitLogPage, Core, Demanded, FamilyInspector, Fenced, Pinned,
    ProducerStats, Recipe, Recipes, RecordWatchPoller, RuntimeCaseBuilder, RuntimeGovernanceTx,
    RuntimeHome, RuntimeHomeReview, RuntimeRecipeBuilder, RuntimeScheduleWrite, RuntimeSession,
    RuntimeSnapshot, ScheduleRegistry,
};
use worth_relational::{
    CausalBudget, DerivedCauseTree, EffectQuestion, ImpactReport, Reader, Tx, WatchFootprint,
};

use crate::home::{GovernanceTx, Home};
use crate::read::{ReadHead, Reads};
use crate::session::{ConflictReview, Session};
use crate::write::{write_in, Draft};
use crate::Error;

impl<P: ProgramScope> RuntimeHome<P> for Home<P> {
    type Snapshot = ReadHead<P>;
    type LogPage = CommitLogPage;

    fn from_runtime(
        core: Arc<Core>,
        schedules: Arc<ScheduleRegistry>,
        resources: Arc<OnceLock<P::Resources>>,
    ) -> Self {
        Home::from_core(core, schedules, resources)
    }

    fn install_resource_rebuilder(
        &self,
        rebuilder: Arc<dyn Fn(&Self) -> Result<P::Resources, Error> + Send + Sync>,
    ) {
        self.rebuilder.get_or_init(|| rebuilder);
    }

    fn fork_with_core(&self, core: Arc<Core>) -> Result<Self, Error> {
        let resources = Arc::new(OnceLock::new());
        let mut forked = Home::from_core(core, Arc::clone(&self.schedules), Arc::clone(&resources));
        forked.rebuilder = Arc::clone(&self.rebuilder);
        if let Some(rebuilder) = self.rebuilder.get() {
            let built = rebuilder(&forked)?;
            resources.get_or_init(|| built);
        } else if let Some(res) = self.resources.get() {
            resources.get_or_init(|| res.clone());
        }
        Ok(forked)
    }

    fn runtime_core(&self) -> &Arc<Core> {
        &self.core
    }

    fn runtime_schedules(&self) -> &Arc<ScheduleRegistry> {
        &self.schedules
    }

    fn runtime_resources(&self) -> &Arc<OnceLock<P::Resources>> {
        &self.resources
    }

    fn family_inspector() -> FamilyInspector {
        crate::read::install_families
    }

    fn register_part_folds(recipes: &mut Recipes) {
        crate::read::register_part_folds::<P>(recipes);
    }

    fn pin_head(
        core: &Arc<Core>,
        branch: BranchId,
        reader: Reader,
    ) -> Result<Self::Snapshot, Error> {
        ReadHead::head(core, branch, reader)
    }

    fn pin_at(
        core: &Arc<Core>,
        branch: BranchId,
        reader: Reader,
        commit: CommitId,
    ) -> Result<Self::Snapshot, Error> {
        ReadHead::at(core, branch, reader, commit)
    }

    fn history_page(
        core: &Arc<Core>,
        branch: BranchId,
        reader: Reader,
        after: Option<CommitId>,
        limit: usize,
    ) -> Result<Self::LogPage, Error> {
        worth_query_runtime::history_page(core, branch, reader, after, limit)
    }

    fn branch_divergence(
        core: &Arc<Core>,
        reader: Reader,
        branch: BranchId,
        other: BranchId,
    ) -> Result<worth_home::Divergence, Error> {
        crate::session::branch_divergence(core, reader, branch, other)
    }
}

impl<P: WorthProgram> RuntimeHomeReview<P> for Home<P> {
    type Review = ConflictReview<P>;

    fn saved_review(
        core: &Arc<Core>,
        reader: Reader,
        target: BranchId,
        source: BranchId,
        intent: &worth_home::BranchIntent,
    ) -> Result<Option<Self::Review>, Error> {
        crate::session::saved_review(core, reader, target, source, intent)
    }
}

impl<P: ProgramScope, W: QuestionSpec> RuntimeRecipeBuilder<P, W> for Home<P> {
    type Reads<'r> = Reads<'r, P, W>;

    fn build_recipe(
        answer: impl Fn(&Self::Reads<'_>, &W::Question) -> Result<W::Output, Demanded<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Recipe {
        crate::read::installed::<P, W>(answer)
    }
}

impl<P: ProgramScope, A: Approves> RuntimeCaseBuilder<P, A> for Home<P> {
    type Reads<'r> = Reads<'r, P, A::Case>;

    fn build_case<F: CaseCallback<P, A, Self>>(decl: ProducerDecl, produce: F) -> CaseProducer {
        Arc::new(move |core, view, action, slots, seal| {
            let input = A::from_slots(slots)?;
            let fenced = Fenced {
                posture: view.posture()?.into(),
                view: view.with_deadlines(None),
            };
            ReadHead::<P>::side(core, fenced, view.audience().into()).evaluate_case::<A::Case>(
                decl,
                action,
                slots,
                seal,
                |reads, subject| produce.call(reads, subject, &input),
            )
        })
    }
}

impl<P: ProgramScope, A> RuntimeScheduleWrite<P, A> for Home<P> {
    type Draft<'d> = Draft<'d, P, A>;

    fn run_scheduled(
        core: &Arc<Core>,
        tx: &mut Tx,
        decl: &ActionDecl,
        occurrence: &Occurrence,
        resources: &P::Resources,
        handler: fn(&mut Self::Draft<'_>, &Occurrence, &P::Resources) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let view = tx.view()?;
        write_in(core, (tx, &view), Some(decl), resources, |d| {
            handler(d, occurrence, resources)
        })
        .map(|_| ())
    }

    fn run_transition<T, R, E: From<Error>>(
        core: &Arc<Core>,
        principal: EntityId,
        branch: BranchId,
        resources: &P::Resources,
        input: T,
        migrate: fn(&mut Self::Draft<'_>, T, &P::Resources) -> Result<R, E>,
    ) -> Result<(R, worth_home::Receipt), E>
    where
        P: WorthProgram,
    {
        struct Raised<E>(E);
        impl<E: From<Error>> From<worth_relational::Error> for Raised<E> {
            fn from(err: worth_relational::Error) -> Self {
                Self(Error::from(err).into())
            }
        }
        core.require_open()?;
        let mut input = Some(input);
        core.rel
            .with_program_transition(principal, branch, |tx| -> Result<R, Raised<E>> {
                let view = tx.view()?;
                let arg = input
                    .take()
                    .ok_or_else(|| Raised(Error::release_unavailable().into()))?;
                let (answer, log) = write_in(core, (tx, &view), None, resources, |d| {
                    migrate(d, arg, resources)
                })
                .map_err(Raised)?;
                crate::write::note(core, tx, principal, log.summary)
                    .map_err(|e| Raised(Error::from(e).into()))?;
                Ok(answer)
            })
            .map_err(|Raised(e)| e)
    }
}

impl<P: ProgramScope> RuntimeSession<P> for Session<P> {
    fn runtime_core(&self) -> &Arc<Core> {
        &self.inner.core
    }

    fn runtime_reader(&self) -> Reader {
        self.reader()
    }

    fn runtime_branch(&self) -> Result<BranchId, Error> {
        self.current_branch()
    }

    fn runtime_require_branch(&self, branch: BranchId, ability: Ability) -> Result<(), Error> {
        self.inner.require_branch(branch, ability)
    }

    fn runtime_watch_record<R: WorthRecord>(
        &self,
        core: &Arc<Core>,
        key: &R::Key,
        effect: Option<u64>,
        wake: Box<dyn Fn() + Send + Sync>,
    ) -> Result<RecordWatchPoller, Error>
    where
        P: Declares<Record, R>,
    {
        if !Arc::ptr_eq(core, &self.inner.core) {
            return Err(Error::unsupported(
                R::ROW_NAME,
                "a record is watched by a session of its own home",
            ));
        }
        let mut cursor = self.inner.changes()?.cursor;
        let encoded = R::encode_record_key(key)?;
        let record = worth_query_runtime::record_of(core, R::ROW_NAME, &encoded)?;
        let mut footprint = WatchFootprint::new().home_record(record);
        if let Some(id) = effect {
            footprint = footprint.home_record(worth_relational::effect_key(id));
        }
        cursor.narrow(footprint)?;
        cursor.rouse(wake)?;
        Ok(Box::new(move || {
            let wake = cursor.poll()?;
            cursor.delivered();
            Ok(wake.owed.any())
        }))
    }

    fn runtime_branch_moves(&self) -> worth_signal::DeliveryCursor<BranchId> {
        self.inner.branch_moves_cursor()
    }

    fn runtime_follows_moves(&self, moves: &worth_signal::DeliveryCursor<BranchId>) -> bool {
        self.inner.follows(moves)
    }
}

impl<P> RuntimeSnapshot<P> for ReadHead<P> {
    fn runtime_pinned(&self) -> Result<&Arc<Pinned>, Error> {
        self.inner.pinned_arc()
    }

    fn runtime_why_derived<E: WorthEntity, T: FieldType, I>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<Option<DerivedCauseTree<FieldId>>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.why_derived::<E, T, I>(entity, field, budget)
    }

    fn runtime_impact<E: WorthEntity, T: FieldType, I>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<ImpactReport<FieldId>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.impact::<E, T, I>(entity, field, budget)
    }

    fn runtime_impact_many(
        &self,
        seeds: &[(EntityId, FieldId)],
        budget: CausalBudget,
    ) -> Result<Vec<ImpactReport<FieldId>>, Error> {
        self.inner.impact_many(seeds, budget)
    }

    fn runtime_question_stats<W: QuestionSpec>(
        &self,
        core: &Arc<Core>,
        question: Option<&W::Question>,
    ) -> Result<ProducerStats, Error>
    where
        P: Declares<Producer, W>,
    {
        crate::read::question_stats::<W>(core, &self.inner, question)
    }

    fn runtime_aspects_read(&self) -> Result<u64, Error> {
        self.inner.aspects_read()
    }

    fn runtime_lookup_work(&self) -> Result<(u64, u64), Error> {
        Ok(self.inner.pinned()?.view()?.lookup_work())
    }

    fn runtime_rows_projected(&self) -> u64 {
        self.inner.rows_projected()
    }
}

impl<P, const WRITE: bool> RuntimeGovernanceTx<P, WRITE> for GovernanceTx<'_, P, WRITE> {
    fn runtime_parts(&mut self) -> (&mut Tx, &Arc<Core>) {
        (self.tx, self.core)
    }

    fn runtime_require_effect_question(
        &mut self,
        question: EffectQuestion,
        row: EntityId,
    ) -> Result<(), Error> {
        let fence = crate::write::effect_fence(self.core, self.tx, question, row)?;
        self.tx.require_effect_fence(fence);
        Ok(())
    }

    fn runtime_schedule_as<S: WorthAction<Basis = Latest>>(
        &mut self,
        actor: EntityId,
        name: &[u8],
        temporal: worth_signal::Temporal,
    ) -> Result<EntityId, Error>
    where
        P: WorthProgram + Declares<Action, S>,
    {
        worth_query_runtime::schedulable(&S::ACTION)?;
        let schedule = worth_query_runtime::schedule_id(name);
        self.tx.define_schedule_as(
            worth_relational::ScheduleSpec::new(
                schedule,
                temporal,
                worth_query_runtime::action_id(&S::ACTION),
            ),
            Some(actor),
        )?;
        Ok(schedule)
    }
}
