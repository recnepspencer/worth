//! Internal runtime traits connecting `worth-query-host`, `worth-query-open`,
//! and `worth-query-ops` through `worth-query-runtime` without leaking bridge
//! types onto `worth-query-host`'s public root.

mod draft;
mod draft_ops;
mod drivers;
mod ops;
mod read;

use std::marker::PhantomData;
use std::sync::Arc;

use worth_home::Occurrence;
use worth_id::{BranchId, CommitId, EntityId};
use worth_query_decl::lowering::{
    Action, ActionDecl, Approves, Declares, Entity, FieldId, FieldRef, FieldType, Latest, Producer,
    ProducerDecl, Record, WorthAction, WorthApprovalCase, WorthEntity, WorthRecipe, WorthRecord,
};
use worth_query_decl::{EntityRef, WorthProgram};
use worth_relational::{CausalBudget, DerivedCauseTree, EffectQuestion, ImpactReport, Reader, Tx};

use super::{CaseProducer, Core, Pinned, Recipe, Recipes, ScheduleRegistry};
use crate::memo::ProducerStats;
use crate::{Demanded, Error};

pub use draft::{RuntimeDraft, RuntimeRefTransaction, RuntimeSessionSupply};
pub use draft_ops::RuntimeDraftOps;
pub use drivers::{
    ChangesDriver, LiveFoldDriver, LiveSettledDriver, RawSettledDelta, RawSettledFrame,
    RawSettledPage, SignedPlanState, StagedSignedState,
};
pub use ops::{
    RuntimeBranchesOps, RuntimeCommitted, RuntimeConflictReviewOps, RuntimeLive, RuntimeLiveGroup,
    RuntimeQueryPage, RuntimeReadiness, RuntimeRefTxOps, RuntimeSessionOps,
};
pub use read::{RuntimeComputeOps, RuntimeReadOps};

/// A case row bound to the producing call with all its ordered references.
/// Only the confined reader for this evaluation can issue the output.
pub struct CaseOutput<'read, C> {
    row: C,
    read: PhantomData<&'read ()>,
}

/// Runtime-only constructor for [`CaseOutput`], called exclusively by
/// `Confined::case`. Never re-exported on public facades.
pub fn case_output_from_confined<'read, C>(row: C) -> CaseOutput<'read, C> {
    CaseOutput {
        row,
        read: PhantomData,
    }
}

/// Runtime-only destructor for [`CaseOutput`], called exclusively during
/// confined approval-case evaluation. Never re-exported on public facades.
pub fn case_output_into_row<C>(output: CaseOutput<'_, C>) -> C {
    output.row
}

/// Poller behind `worth_query_ops::RecordWatch`.
pub type RecordWatchPoller = Box<dyn FnMut() -> Result<bool, Error> + Send>;

/// Hook installed on `Core::attach` to register answer-family custody.
pub type FamilyInspector = fn(&Arc<Core>) -> Result<(), Error>;

/// A typed source slot, without a caller-supplied digest or storage key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EffectField {
    entity: EntityId,
    index: usize,
}

impl EffectField {
    pub fn new<E: WorthEntity, F: worth_query_decl::lowering::BlobSlot, const I: u16>(
        id: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Self {
        Self {
            entity: id.id(),
            index: field.index(),
        }
    }

    pub fn entity(self) -> EntityId {
        self.entity
    }

    pub fn index(self) -> usize {
        self.index
    }
}

/// Internal seam implemented by `worth_query_host::Home<P>`.
// v2-guard: law-trait
pub trait RuntimeHome<P: worth_query_decl::lowering::ProgramScope>: Sized + Clone {
    type Snapshot;
    type LogPage;

    fn from_runtime(
        core: Arc<Core>,
        schedules: Arc<ScheduleRegistry>,
        resources: Arc<std::sync::OnceLock<P::Resources>>,
    ) -> Self;
    fn install_resource_rebuilder(
        &self,
        rebuilder: Arc<dyn Fn(&Self) -> Result<P::Resources, Error> + Send + Sync>,
    );
    fn fork_with_core(&self, core: Arc<Core>) -> Result<Self, Error>;
    fn runtime_core(&self) -> &Arc<Core>;
    fn runtime_schedules(&self) -> &Arc<ScheduleRegistry>;
    fn runtime_resources(&self) -> &Arc<std::sync::OnceLock<P::Resources>>;
    fn family_inspector() -> FamilyInspector;

    fn register_part_folds(recipes: &mut Recipes);

    fn pin_head(
        core: &Arc<Core>,
        branch: BranchId,
        reader: Reader,
    ) -> Result<Self::Snapshot, Error>;

    fn pin_at(
        core: &Arc<Core>,
        branch: BranchId,
        reader: Reader,
        commit: CommitId,
    ) -> Result<Self::Snapshot, Error>;

    fn history_page(
        core: &Arc<Core>,
        branch: BranchId,
        reader: Reader,
        after: Option<CommitId>,
        limit: usize,
    ) -> Result<Self::LogPage, Error>;

    fn branch_divergence(
        core: &Arc<Core>,
        reader: Reader,
        branch: BranchId,
        other: BranchId,
    ) -> Result<worth_home::Divergence, Error>;
}

/// Internal seam for restoring saved merge reviews on `IsolatedHome<P>`.
// v2-guard: law-trait
pub trait RuntimeHomeReview<P: WorthProgram> {
    type Review;

    fn saved_review(
        core: &Arc<Core>,
        reader: Reader,
        target: BranchId,
        source: BranchId,
        intent: &worth_home::BranchIntent,
    ) -> Result<Option<Self::Review>, Error>;
}

/// Internal seam for installing typed recipes from `worth-query-open`.
// v2-guard: law-trait
pub trait RuntimeRecipeBuilder<P, W: WorthRecipe> {
    type Confined<'r>;

    fn build_recipe(
        answer: impl Fn(&Self::Confined<'_>, &W::Question) -> Result<W::Output, Demanded<W::Refusal>>
            + Send
            + Sync
            + 'static,
    ) -> Recipe;
}

/// Internal callback adapter avoiding HRTB-GAT projection limits.
// v2-guard: law-trait
pub trait CaseCallback<P, A: Approves, B: RuntimeCaseBuilder<P, A>>: Send + Sync + 'static {
    fn call<'r>(
        &self,
        reads: &B::Confined<'r>,
        subject: EntityRef<<A::Case as WorthApprovalCase>::Subject>,
        input: &A,
    ) -> Result<CaseOutput<'r, <A::Case as WorthApprovalCase>::Output>, Error>;
}

/// Internal seam for installing typed approval cases from `worth-query-open`.
// v2-guard: law-trait
pub trait RuntimeCaseBuilder<P, A: Approves>: Sized {
    type Confined<'r>;

    fn build_case<F: CaseCallback<P, A, Self>>(decl: ProducerDecl, produce: F) -> CaseProducer;
}

/// Internal seam implemented by `worth_query_host::Home<P>` to execute
/// scheduled handlers and program transitions.
// v2-guard: law-trait
pub trait RuntimeScheduleWrite<P: worth_query_decl::lowering::ProgramScope, A>: Sized {
    type Draft<'d>;

    fn run_scheduled(
        core: &Arc<Core>,
        tx: &mut Tx,
        decl: &ActionDecl,
        occurrence: &Occurrence,
        resources: &P::Resources,
        handler: fn(&mut Self::Draft<'_>, &Occurrence, &P::Resources) -> Result<(), Error>,
    ) -> Result<(), Error>;

    fn run_transition<T, R, E: From<Error>>(
        core: &Arc<Core>,
        principal: EntityId,
        branch: BranchId,
        resources: &P::Resources,
        input: T,
        migrate: fn(&mut Self::Draft<'_>, T, &P::Resources) -> Result<R, E>,
    ) -> Result<(R, worth_home::Receipt), E>
    where
        P: WorthProgram;
}

/// Internal seam implemented by `worth_query_host::Session<P>` for ops/replica extensions.
// v2-guard: law-trait
pub trait RuntimeSession<P> {
    type Snapshot;

    fn runtime_core(&self) -> &Arc<Core>;
    fn runtime_reader(&self) -> Reader;
    fn runtime_branch(&self) -> Result<BranchId, Error>;
    fn runtime_require_branch(
        &self,
        branch: BranchId,
        ability: worth_authz::Ability,
    ) -> Result<(), Error>;
    fn runtime_pin(&self) -> Result<Self::Snapshot, Error>;
    fn runtime_watch_record<R: WorthRecord>(
        &self,
        core: &Arc<Core>,
        key: &R::Key,
        wake: Box<dyn Fn() + Send + Sync>,
    ) -> Result<RecordWatchPoller, Error>
    where
        P: Declares<Record, R>;
    fn runtime_branch_moves(&self) -> worth_signal::DeliveryCursor<BranchId>;
    fn runtime_follows_moves(&self, moves: &worth_signal::DeliveryCursor<BranchId>) -> bool;
    fn runtime_follows_branch(&self, branch: BranchId) -> bool;
}

/// Internal seam implemented by `worth_query_host::PinnedSnapshot<P>` for ops provenance.
// v2-guard: law-trait
pub trait RuntimeSnapshot<P> {
    fn runtime_pinned(&self) -> Result<&Arc<Pinned>, Error>;

    fn runtime_why_derived<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<Option<DerivedCauseTree<FieldId>>, Error>
    where
        P: Declares<Entity, E>;

    fn runtime_impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        entity: EntityRef<E>,
        field: FieldRef<E, T, I>,
        budget: CausalBudget,
    ) -> Result<ImpactReport<FieldId>, Error>
    where
        P: Declares<Entity, E>;

    fn runtime_impact_many(
        &self,
        seeds: &[(EntityId, FieldId)],
        budget: CausalBudget,
    ) -> Result<Vec<ImpactReport<FieldId>>, Error>;

    fn runtime_question_stats<W: WorthRecipe>(
        &self,
        core: &Arc<Core>,
        question: Option<&W::Question>,
    ) -> Result<ProducerStats, Error>
    where
        P: Declares<Producer, W>;

    fn runtime_aspects_read(&self) -> Result<u64, Error>;
    fn runtime_rows_projected(&self) -> u64;
}

/// Internal seam implemented by `worth_query_host::GovernanceTx<'_, P, WRITE>`.
// v2-guard: law-trait
pub trait RuntimeGovernanceTx<P, const WRITE: bool> {
    fn runtime_parts(&mut self) -> (&mut Tx, &Arc<Core>);

    fn runtime_require_effect_question(
        &mut self,
        question: EffectQuestion,
        row: EntityId,
    ) -> Result<(), Error>;

    fn runtime_schedule_as<S: WorthAction<Basis = Latest>>(
        &mut self,
        actor: EntityId,
        name: &[u8],
        temporal: worth_signal::Temporal,
    ) -> Result<EntityId, Error>
    where
        P: WorthProgram + Declares<Action, S>;
}
