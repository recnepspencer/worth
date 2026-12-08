//! A decision and a commit invariant that fold the same index a Session does.
use super::schema::*;
use std::cell::RefCell;
use worth_query_decl::facade::application_query::{
    ApplicationManagedIndexBinding, ApplicationManagedIndexColdSource,
};
use worth_query_decl::facade::application_schema::*;
use worth_query_host::facade::{
    application_invariants::*,
    ordered_index::{WorthQueryBox3DF64, WorthQuerySpatialBox3D},
    primary_graph::{
        CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
        WorthQueryInvariantMutationTarget as Target, WorthQueryOperationBodyDenial,
    },
};

/// A complete fold and the fold of one key range, from one observation.
pub type Folds = (WorthQuerySpatialBox3D, WorthQuerySpatialBox3D);

/// What this thread's last commit folded, and what it raced.
#[derive(Default)]
struct Observed {
    range: Option<(u64, u64)>,
    decision: Option<Folds>,
    committed: Option<Folds>,
    proposed: Option<Folds>,
    competitor: Option<Box<dyn FnOnce()>>,
}

thread_local! {
    static OBSERVED: RefCell<Observed> = RefCell::default();
}

fn observe<R>(body: impl FnOnce(&mut Observed) -> R) -> R {
    OBSERVED.with(|observed| body(&mut observed.borrow_mut()))
}

/// Ask this thread's invariant to fold `first..=last` while the guard lives.
pub fn fold_range_at_commit(first: u64, last: u64) -> CommitFoldRange {
    observe(|observed| observed.range = Some((first, last)));
    CommitFoldRange
}

#[must_use]
pub struct CommitFoldRange;

impl Drop for CommitFoldRange {
    fn drop(&mut self) {
        observe(|observed| observed.range = None);
    }
}

pub fn take_decision() -> Option<Folds> {
    observe(|observed| observed.decision.take())
}

/// The `(committed, proposed)` folds of this thread's last commit.
pub fn take_commit() -> Option<(Folds, Folds)> {
    observe(|observed| observed.committed.take().zip(observed.proposed.take()))
}

/// Runs `competitor` between this thread's next survey decision and its commit.
pub fn race_next_survey(competitor: impl FnOnce() + 'static) {
    observe(|observed| observed.competitor = Some(Box::new(competitor)));
}

pub fn everywhere() -> FindEdges {
    FindEdges {
        model: MODEL.to_owned(),
        region: WorthQueryBox3DF64::from_f64([-1.0e9; 3], [1.0e9; 3]),
    }
}

pub struct Surveyor;

impl OperationHandler<SpatialSchema, SurveyModelBinding> for Surveyor {
    fn decide(
        &self,
        input: &SurveyModel,
        reader: &mut DecisionReader<'_, '_, '_, SpatialSchema, SurveyModelBinding>,
    ) -> Result<Target<SpatialSchema, Model>, HandlerFailure<WorthQueryOperationBodyDenial>> {
        survey(input, reader).map_err(HandlerFailure::Execution)
    }

    fn build_candidate(
        &self,
        input: &SurveyModel,
        model: Target<SpatialSchema, Model>,
        writer: &mut CandidateWriter<'_, SpatialSchema, SurveyModelBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        if let Some(competitor) = observe(|observed| observed.competitor.take()) {
            competitor();
        }
        let stamp = writer.projected_entity(&model).and_then(|model| {
            writer.write_optional_field(&model, ModelRow::COL.surveyed, Some(input.last))
        });
        stamp.map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))
    }
}

fn survey(
    input: &SurveyModel,
    reader: &mut DecisionReader<'_, '_, '_, SpatialSchema, SurveyModelBinding>,
) -> Result<Target<SpatialSchema, Model>, HandlerExecutionDenial> {
    let model = reader.resolve_entity(ModelRow::COL.model_id, input.model.clone())?;
    if !super::decision_hits::observe(reader)? {
        let whole = reader.index_root_summary::<EdgeBoxes, _>(everywhere())?;
        let range =
            reader.index_range_summary::<EdgeBoxes, _>(everywhere(), input.first..=input.last)?;
        observe(|observed| {
            observed.decision = Some((whole.into_summary(), range.into_summary()));
        });
    }
    reader.entity(&model, Model::reference())?;
    reader.field(&model, ModelRow::COL.surveyed)?;
    reader.mutation_target(&model)
}

pub struct FoldsAtCommit;
impl ApplicationInvariantMarkerIdentity<SpatialSchema> for FoldsAtCommit {
    const IDENTIFIER: &'static str = "spatial-folds-at-commit";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}

pub fn definition() -> ApplicationInvariantDefinition<SpatialSchema, FoldsAtCommit> {
    let closure = || {
        [
            ApplicationInvariantScopeTarget::Entity("Model".into()),
            ApplicationInvariantScopeTarget::Entity("Edge".into()),
            ApplicationInvariantScopeTarget::Relation("ModelEdges".into()),
        ]
    };
    ApplicationInvariantDefinition::new(
        FoldsAtCommit::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        RelationalInvariantWorkBudget::new(None),
        ApplicationInvariantOperationalContract::new(
            ApplicationInvariantEnforcement::BlockCommit,
            [ApplicationInvariantGroup::SchemaCompliance],
            closure(),
            closure(),
            "primary-relational-provider",
            ApplicationInvariantCostPosture::Touched,
        ),
    )
    .managed_index_source(EdgeBoxes::reference())
    .managed_index_cold_sources(ApplicationManagedIndexColdSource::AdmitRebuild)
}

pub fn resolve(
    resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, SpatialSchema>,
) -> Result<Rule, String> {
    Ok(Rule {
        model: resolver.typed_entity(Model::reference()).ok_or("model")?,
        edges: resolver
            .typed_managed_index(EdgeBoxes::reference())
            .ok_or("edge boxes")?,
    })
}

pub struct Rule {
    model: WorthQueryApplicationInvariantEntityBinding<SpatialSchema, Model>,
    edges: WorthQueryApplicationInvariantManagedIndexBinding<SpatialSchema, EdgeBoxes>,
}

impl WorthQueryApplicationInvariantRule<SpatialSchema> for Rule {
    type Scope = WorthQueryPreparedInvariantManagedIndex<SpatialSchema, EdgeBoxes>;
    type Refusal = ();
    type RefusalBinding = WorthQueryEmptyInvariantRefusal;

    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, SpatialSchema>,
    ) -> Result<Self::Scope, WorthQueryApplicationInvariantError> {
        super::indexed_scope::record_other_index(
            || Ok(planner.retain_managed_index(&self.edges)?),
        )?;
        super::ordinary_scope::record_foreign_index(|| {
            let index = planner.retain_managed_index(&self.edges)?;
            super::ordinary_scope::record_foreign_scope(|| {
                planner.observed_scope(&index, &self.model)
            })?;
            Ok(index)
        })?;
        let index = planner.retain_managed_index(&self.edges)?;
        super::ordinary_scope::record_foreign_scope(|| {
            planner.observed_scope(&index, &self.model)
        })?;
        Ok(index)
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, SpatialSchema>,
        edges: &Self::Scope,
    ) -> Result<WorthQueryApplicationInvariantVerdict<()>, WorthQueryApplicationInvariantError>
    {
        if let Some((first, last)) = observe(|observed| observed.range) {
            let pair = context.managed_index(edges)?;
            let (committed, proposed) = (pair.committed(), pair.proposed());
            let folds = (
                committed.root_summary()?.into_summary(),
                committed.range_summary(first..=last)?.into_summary(),
            );
            observe(|observed| observed.committed = Some(folds));
            let folds = (
                proposed.root_summary()?.into_summary(),
                proposed.range_summary(first..=last)?.into_summary(),
            );
            observe(|observed| observed.proposed = Some(folds));
        }
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}
