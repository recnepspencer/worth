//! Classify and validate the draft before reserving World publication.
use super::derived_touches::FreshFamilies;
use super::draft::DraftBasis;
use super::outcome::MergeWork;
use super::settlement::{ChangeContent, JudgedMerge};
use super::*;
use worth_merge_algebra::disclosure::{classify_visible, VisibleAnswer};
use worth_relational::facade::{lineage::CommitNamingPlan, transactions::WorkerIntentBatch};
pub(super) enum StagedDecision {
    AlreadyCurrent,
    Conflicted(WorthQueryMergePreview),
    Shown(WorthQueryMergePreview),
    Judge {
        preview: WorthQueryMergePreview,
        batch: Option<WorkerIntentBatch>,
        naming: Option<CommitNamingPlan>,
    },
}

enum Classification {
    Decided(Decided),
    Judge {
        preview: WorthQueryMergePreview,
        batch: Option<WorkerIntentBatch>,
        naming: Option<CommitNamingPlan>,
    },
}

pub(super) fn classify<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    policies: &WorthQueryMergePolicies<Schema>,
    drafting: Drafting<'_>,
) -> Result<StagedDecision, Denial> {
    let Drafting {
        target,
        source,
        patch,
        shown,
        resolutions,
        purpose,
    } = drafting;
    let execution = &phase.checked_execution_request_for(&application.inner.product_runtime)?;
    let provider = &application.inner.primary_provider;
    let graph = provider.graph_ref();
    let layout = graph.layout_ref();
    let merges = patch.is_none();
    let program = |observed| custody::selected_program(application, phase, observed);
    custody::admit_programs(&program(target)?, &program(source)?)?;
    // Whether either branch has an effect in flight depends on all it ran, so only a
    // caller shown the whole product is told.
    if merges && shown.is_whole() {
        custody::admit_settled_dispatches([target, source].into_iter().any(|branch| {
            provider.has_outstanding_dispatch_for_branch(branch.lifecycle_incarnation())
        }))?;
    }
    if patch.is_none() && shown.is_whole() {
        let lane = provider.application_branch_commit_lane(target);
        let _coordination = lane.enter();
        let _settled = obligation_custody::lock_admitted(application, execution, target, source)?;
    }
    let policies = policies.install(&layout)?;
    // What the schema and programs refuse is refused before the heads are compared:
    // to a caller shown part of the product, whether they are one commit is not
    // theirs to learn.
    if merges && target.selected_commit() == source.selected_commit() {
        return Ok(StagedDecision::AlreadyCurrent);
    }
    let port = application.inner.product_runtime.owner_ref().branch_port();
    let mut regions = MergeRegions::find(&port, execution, target, source)?;
    if merges
        && regions
            .bases()
            .any(|base| base.identity() == source.selected_commit())
    {
        return Ok(StagedDecision::AlreadyCurrent);
    }
    if merges && regions.bases().len() > 1 {
        regions.synthesize(&port, execution, [target, source])?;
    }
    let review = match merges && shown.is_whole() {
        true => Some(WorthQueryMergeReview::of(
            application,
            execution,
            (target, source),
        )?),
        false => None,
    };
    let classification = graph.with_runtime(execution, |runtime| {
        DraftBasis {
            graph,
            runtime,
            execution,
            layout: &layout,
            policies: &policies,
            shown,
            review,
            regions: &regions,
            target,
            source,
            patch,
            resolutions,
            elevation: &ElevationKinds::installed(application),
            fresh: &FreshFamilies::installed(application),
            target_changes: purpose == DraftPurpose::PreviewWithTargetChanges,
        }
        .classify()
    })?;
    Ok(match classification {
        Classification::Decided(Decided::AlreadyCurrent) => StagedDecision::AlreadyCurrent,
        Classification::Decided(Decided::Conflicted(preview)) => {
            StagedDecision::Conflicted(preview)
        }
        Classification::Decided(Decided::Shown(preview)) => StagedDecision::Shown(preview),
        Classification::Decided(Decided::Clean(preview, _)) => StagedDecision::Shown(preview),
        Classification::Judge { preview, .. } if purpose == DraftPurpose::Owed => {
            StagedDecision::Shown(preview)
        }
        Classification::Judge {
            preview,
            batch,
            naming,
        } => StagedDecision::Judge {
            preview,
            batch,
            naming,
        },
    })
}

pub(super) fn decide<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    policies: &WorthQueryMergePolicies<Schema>,
    drafting: Drafting<'_>,
) -> Result<Decided, Denial> {
    let (target, source, settling) = (
        drafting.target,
        drafting.source,
        drafting.purpose == DraftPurpose::Settle,
    );
    let execution = &phase.checked_execution_request_for(&application.inner.product_runtime)?;
    let (mut preview, batch, naming) = match classify(application, phase, policies, drafting)? {
        StagedDecision::AlreadyCurrent => return Ok(Decided::AlreadyCurrent),
        StagedDecision::Conflicted(preview) => return Ok(Decided::Conflicted(preview)),
        StagedDecision::Shown(preview) => return Ok(Decided::Shown(preview)),
        StagedDecision::Judge {
            preview,
            batch,
            naming,
        } => (preview, batch, naming),
    };
    let content = ChangeContent::Retained(source.basis().relational_basis());
    match judge_change(
        application,
        execution,
        (target, content),
        (batch, naming),
        settling,
    )? {
        Ok(prepared) => Ok(Decided::Clean(preview, prepared)),
        Err(violated) => {
            preview.conflicts.push(violated);
            Ok(Decided::Conflicted(preview))
        }
    }
}

/// Validate a staged settlement transaction and prepare its predicate notices.
pub(super) fn validate_staged<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    target: &ProductBranchObservation,
    transaction: worth_relational::facade::mvcc::BranchBoundRelationalTransaction,
) -> Result<Result<PreparedMerge, WorthQueryMergeConflict>, Denial> {
    let provider = &application.inner.primary_provider;
    let factory = provider.begin_predicate_preparation(execution, target)?;
    let judged = provider.graph_ref().with_runtime(execution, |runtime| {
        settlement::validate_transaction(runtime, execution, transaction, factory.as_deref())
    })?;
    match judged {
        JudgedMerge::Admitted(proposal) => {
            let mut prepared = PreparedMerge::new(proposal);
            if let Some(factory) = factory {
                prepared.retain_predicate(execution, factory)?;
            }
            Ok(Ok(prepared))
        }
        JudgedMerge::Violates(conflict) => Ok(Err(conflict)),
    }
}

/// Judge a drafted change by every rule a commit on `target` meets. A settling
/// change is also prepared for the predicates its publication notifies.
pub(super) fn judge_change<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    (target, content): (&ProductBranchObservation, ChangeContent<'_>),
    (batch, naming): (Option<WorkerIntentBatch>, Option<CommitNamingPlan>),
    settling: bool,
) -> Result<Result<PreparedMerge, WorthQueryMergeConflict>, Denial> {
    let provider = &application.inner.primary_provider;
    let factory = if settling {
        provider.begin_predicate_preparation(execution, target)?
    } else {
        None
    };
    let basis = target.basis().relational_basis();
    let admission = settlement::judgment(application, basis)?;
    let judged = provider.graph_ref().with_runtime(execution, |runtime| {
        settlement::judge(
            runtime,
            execution,
            (basis, content),
            (batch, naming),
            admission,
            factory.as_deref(),
        )
    })?;
    match judged {
        JudgedMerge::Admitted(proposal) => {
            let mut prepared = PreparedMerge::new(proposal);
            if let Some(factory) = factory {
                prepared.retain_predicate(execution, factory)?;
            }
            Ok(Ok(prepared))
        }
        JudgedMerge::Violates(conflict) => Ok(Err(conflict)),
    }
}

impl DraftBasis<'_> {
    fn classify(&self) -> Result<Classification, Denial> {
        let draft = self.draft()?;
        let unchanged = match self.patch {
            Some(_) => draft.touched == 0 && draft.conflicts.is_empty(),
            None => draft.source_unchanged,
        };
        let reported = draft.changes.len() + draft.conflicts.len();
        match classify_visible(self.shown.is_whole(), unchanged, reported) {
            VisibleAnswer::AlreadyCurrent => {
                return Ok(Classification::Decided(Decided::AlreadyCurrent))
            }
            VisibleAnswer::Decided => {}
        }
        let bases = self.regions.bases();
        let read = self.shown.is_whole().then(|| MergeWork {
            bases: bases.map(|base| *base.identity()).collect(),
            review: self.review,
            records: draft.touched,
            commits: self.regions.walked(),
            derived: draft.derived.into_iter().collect(),
        });
        let preview = WorthQueryMergePreview {
            changes: draft.changes,
            conflicts: draft.conflicts,
            read,
            authorization: None,
            target_changes: draft.target_changes,
        };
        if !self.shown.is_whole() {
            return Ok(Classification::Decided(Decided::Shown(preview)));
        }
        if !preview.conflicts.is_empty() {
            return Ok(Classification::Decided(Decided::Conflicted(preview)));
        }
        Ok(Classification::Judge {
            preview,
            batch: draft.intents.into_batch(),
            naming: draft.naming,
        })
    }
}
