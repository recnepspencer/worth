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

use std::sync::Arc;

use worth_authz::Ability;
use worth_home::Occurrence;
use worth_id::{BranchId, CommitId, EntityId};
use worth_query_decl::{
    lowering::ActionDecl, lowering::FieldId, lowering::ProducerDecl, Approves, Declares, Entity,
    EntityRef, FieldRef, FieldType, Producer, Record, WorthEntity, WorthProgram, WorthRecipe,
    WorthRecord,
};
use worth_query_runtime::{
    CaseCallback, CaseProducer, CommitLogPage, Core, Demanded, FamilyInspector, Fenced, Pinned,
    ProducerStats, Recipe, Recipes, RecordWatchPoller, RuntimeCaseBuilder, RuntimeGovernanceTx,
    RuntimeHome, RuntimeHomeReview, RuntimeRecipeBuilder, RuntimeScheduleWrite, RuntimeSession,
    RuntimeSnapshot, ScheduleRegistry,
};
use worth_relational::{
    CausalBudget, DerivedCauseTree, EffectQuestion, ImpactReport, Reader, Tx, WatchFootprint,
};
use worth_value::Value;

use crate::home::{GovernanceTx, Home};
use crate::read::{Confined, PinnedSnapshot};
use crate::session::{ConflictReview, Session};
use crate::write::{write_in, Draft};
use crate::Error;

impl<P> RuntimeHome<P> for Home<P> {
    type Snapshot = PinnedSnapshot<P>;
    type LogPage = CommitLogPage;

    fn from_runtime(core: Arc<Core>, schedules: Arc<ScheduleRegistry>) -> Self {
        Home::from_core(core, schedules)
    }

    fn runtime_core(&self) -> &Arc<Core> {
        &self.core
    }

    fn runtime_schedules(&self) -> &Arc<ScheduleRegistry> {
        &self.schedules
    }

    fn family_inspector() -> FamilyInspector {
        crate::read::install_families
    }

    fn register_part_folds(recipes: &mut Recipes)
    where
        P: worth_query_decl::lowering::ProgramScope,
    {
        crate::read::register_part_folds::<P>(recipes);
    }

    fn pin_head(
        core: &Arc<Core>,
        branch: BranchId,
        reader: Reader,
    ) -> Result<Self::Snapshot, Error> {
        PinnedSnapshot::head(core, branch, reader)
    }

    fn pin_at(
        core: &Arc<Core>,
        branch: BranchId,
        reader: Reader,
        commit: CommitId,
    ) -> Result<Self::Snapshot, Error> {
        PinnedSnapshot::at(core, branch, reader, commit)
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

impl<P: 'static, W: WorthRecipe> RuntimeRecipeBuilder<P, W> for Home<P> {
    type Confined<'r> = Confined<'r, P, W>;

    fn build_recipe(
        answer: impl Fn(&Self::Confined<'_>, &W::Question) -> Result<W::Output, Demanded<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Recipe {
        crate::read::installed::<P, W>(answer)
    }
}

impl<P: 'static, A: Approves> RuntimeCaseBuilder<P, A> for Home<P> {
    type Confined<'r> = Confined<'r, P, A::Case>;

    fn build_case<F: CaseCallback<P, A, Self>>(decl: ProducerDecl, produce: F) -> CaseProducer {
        Arc::new(move |core, view, action, slots, seal| {
            let input = A::from_slots(slots)?;
            let fenced = Fenced {
                posture: view.posture()?.into(),
                view: view.with_deadlines(None),
            };
            PinnedSnapshot::<P>::side(core, fenced, view.audience().into()).evaluate_case(
                decl,
                action,
                slots,
                seal,
                |reads, id| produce.call(reads, id, &input),
            )
        })
    }
}

impl<P, A> RuntimeScheduleWrite<P, A> for Home<P> {
    type Draft<'d> = Draft<'d, P, A>;

    fn run_scheduled(
        core: &Arc<Core>,
        tx: &mut Tx,
        decl: &ActionDecl,
        occurrence: &Occurrence,
        handler: &(impl Fn(&mut Self::Draft<'_>, &Occurrence) -> Result<(), Error> + Send + Sync),
    ) -> Result<(), Error> {
        let view = tx.view()?;
        write_in(core, (tx, &view), Some(decl), |d| handler(d, occurrence)).map(|_| ())
    }

    fn run_transition<R>(
        core: &Arc<Core>,
        principal: EntityId,
        branch: BranchId,
        migrate: impl FnOnce(&mut Self::Draft<'_>) -> Result<R, Error>,
    ) -> Result<(R, worth_home::Receipt), Error>
    where
        P: WorthProgram,
    {
        core.require_open()?;
        let (answer, receipt) = core.rel.with_program_transition(principal, branch, |tx| {
            let view = tx.view()?;
            let (answer, log) = write_in(core, (tx, &view), None, migrate)?;
            crate::write::note(core, tx, principal, log.summary)?;
            Ok::<_, Error>(answer)
        })?;
        Ok((answer, receipt))
    }
}

impl<P> RuntimeSession<P> for Session<P> {
    type Snapshot = PinnedSnapshot<P>;

    fn runtime_core(&self) -> &Arc<Core> {
        &self.inner.core
    }

    fn runtime_reader(&self) -> Reader {
        self.reader()
    }

    fn runtime_branch(&self) -> Result<BranchId, Error> {
        self.branch()
    }

    fn runtime_require_branch(&self, branch: BranchId, ability: Ability) -> Result<(), Error> {
        self.inner.require_branch(branch, ability)
    }

    fn runtime_pin(&self) -> Result<Self::Snapshot, Error> {
        self.pin()
    }

    fn runtime_watch_record<R: WorthRecord>(
        &self,
        core: &Arc<Core>,
        key: &[Value],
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
        let record = worth_query_runtime::record_of(core, R::ROW_NAME, key)?;
        let footprint = WatchFootprint::new().home_record(record);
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

    fn runtime_follows_branch(&self, branch: BranchId) -> bool {
        self.inner.follows_branch(branch)
    }
}

impl<P> RuntimeSnapshot<P> for PinnedSnapshot<P> {
    fn runtime_pinned(&self) -> Result<&Arc<Pinned>, Error> {
        self.inner.pinned_arc()
    }

    fn runtime_why_derived<E: WorthEntity, T: FieldType, const I: u16>(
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

    fn runtime_impact<E: WorthEntity, T: FieldType, const I: u16>(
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

    fn runtime_question_stats<W: WorthRecipe>(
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

    fn runtime_schedule_as<S: worth_query_decl::WorthAction<Basis = worth_query_decl::Latest>>(
        &mut self,
        actor: EntityId,
        name: &[u8],
        temporal: worth_signal::Temporal,
    ) -> Result<EntityId, Error>
    where
        P: WorthProgram + Declares<worth_query_decl::Action, S>,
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
