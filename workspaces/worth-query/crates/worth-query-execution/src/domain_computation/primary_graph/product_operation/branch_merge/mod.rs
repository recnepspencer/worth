//! Diffing two commits of a Home, merging one branch into another, and picking or
//! reverting one commit.
//!
//! World answers for ancestry, Relational for what each commit touched and what
//! it holds, and `worth_merge_algebra` for what both sides' changes make.

mod authorization_impact;
mod canonical_order;
mod change;
mod commit_patch;
mod conflict;
mod correspondence;
mod counters;
mod declared_policies;
mod denial;
mod describe;
mod diff;
mod disclosure;
mod draft;
mod entities;
mod entity_draft;
mod explained;
mod intents;
mod opened_sides;
mod outcome;
mod patch_edge;
mod patched_members;
mod policies;
mod readable;
mod records;
mod regions;
mod relation_draft;
mod relations;
mod removals;
mod resolution;
mod review;
mod review_packet;
mod settlement;
mod subject_reach;
mod workflows;

pub use authorization_impact::{WorthQueryAuthorityChange, WorthQueryAuthorizationImpact};
pub use change::{WorthQueryRecordChange, WorthQuerySemanticChange};
pub use commit_patch::{
    patch_branch, WorthQueryPatchOutcome, WorthQueryPatchParent, WorthQueryPatchUse,
    WorthQueryPatchedCommit,
};
pub use conflict::{
    WorthQueryConflictKind, WorthQueryConflictSubject, WorthQueryMergeConflict,
    WorthQueryMergedColumn, WorthQueryMergedEntity, WorthQueryViolatedRule,
};
pub use denial::WorthQueryBranchMergeDenial;
pub use diff::{WorthQueryDiffCursor, WorthQueryDiffPage, WorthQuerySemanticDiff};
pub use disclosure::{
    admit_disclosure, WorthQueryAdmittedDisclosure, WorthQueryDisclosureGrant,
    WorthQueryDisclosureScope,
};
pub use explained::{
    WorthQueryAppliedPolicy, WorthQueryConflictValues, WorthQueryCounterTerm,
    WorthQueryCounterTerms, WorthQueryEvidenceConflict, WorthQueryMemberDecision,
    WorthQueryMergeDecision, WorthQueryRecordValues,
};
pub use outcome::{WorthQueryMergeOutcome, WorthQueryMergePreview, WorthQueryPreviewOutcome};
pub use policies::{
    WorthQueryComparedValues, WorthQueryCustomPolicyIdentity, WorthQueryMergeComparator,
    WorthQueryMergePolicies, WorthQuerySetDiscipline,
};
pub use resolution::{
    WorthQueryMergeResolutions, WorthQueryResolvedSide, WorthQueryUnresolvableConflict,
};
pub use review::{InvalidMergeReview, WorthQueryMergeReview, WorthQueryMergeReviewMismatch};
pub use review_packet::{
    WorthQueryReviewDigest, WorthQueryReviewHeads, WorthQueryReviewPacket,
    WORTH_QUERY_REVIEW_PACKET_VERSION,
};
pub use subject_reach::{
    touched_subjects, WorthQueryReachKey, WorthQueryTouchedSubject, WorthQueryTouchedSubjects,
    WorthQueryTouchingSides,
};
pub use worth_merge_algebra::reconciler::{ComparatorVerdict, ConcurrentRule, CustomPolicyLaws};
pub use worth_merge_algebra::{Sign, SignedDelta};

use worth_execution::ExecutionRequest;
use worth_merge_algebra::disclosure::{classify_visible, VisibleAnswer};
use worth_proof::AdmittedReferenceMove;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    ProductPublicationBindingInternalPort as _, ProductRuntimeInternalPort as _,
};
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::mvcc::ValidatedRelationalProposal;
use worth_runtime_world::facade::{CompositeRuntimeWorldCommit, ProductBranchObservation};

use self::disclosure::Projection;
use self::draft::DraftBasis;
use self::outcome::MergeWork;
use self::patch_edge::PatchEdge;
use self::regions::MergeRegions;
use self::settlement::JudgedMerge;
use self::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::home_branch_catalog::admit_reference_move;
use crate::domain_computation::primary_graph::home_environments::home_product_branch;
use crate::domain_computation::primary_graph::home_world_management::home_world_ports;
use crate::domain_computation::primary_graph::{
    WorthQueryAdvancementPhase, WorthQueryPrimaryGraphApplicationRuntime,
};

/// One decided merge, ready to publish.
enum Decided {
    AlreadyCurrent,
    Conflicted(WorthQueryMergePreview),
    /// Only part of the product was read, so nothing can be published from it.
    Shown(WorthQueryMergePreview),
    Clean(WorthQueryMergePreview, ValidatedRelationalProposal),
}

/// What one decision compares, and how much of it may be read.
struct Drafting<'a> {
    target: &'a ProductBranchObservation,
    source: &'a ProductBranchObservation,
    patch: Option<PatchEdge<'a>>,
    shown: &'a Projection,
    resolutions: &'a WorthQueryMergeResolutions,
}

/// The net changes from one commit to another.
pub fn diff_commits<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    disclosed: &WorthQueryAdmittedDisclosure,
    from: &ProductBranchObservation,
    to: &ProductBranchObservation,
) -> Result<WorthQuerySemanticDiff, Denial> {
    let provider = application.inner.runtime.primary_provider_ref();
    let graph = provider.graph_ref();
    let port = home_world_ports(application).branch_port();
    let regions = MergeRegions::find(&port, execution, from, to)?;
    graph.with_runtime(execution, |runtime| {
        diff::DiffBasis {
            runtime,
            execution,
            layout: &graph.layout_ref(),
            shown: &disclosed.0,
        }
        .between(&regions, from, to)
    })
}

/// What merging `source` into `target` would do.
pub fn preview_branch_merge<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    policies: &WorthQueryMergePolicies<Schema>,
    disclosed: &WorthQueryAdmittedDisclosure,
    (target, source): (&ProductBranchObservation, &ProductBranchObservation),
) -> Result<WorthQueryPreviewOutcome, Denial> {
    let drafting = Drafting {
        target,
        source,
        patch: None,
        shown: &disclosed.0,
        resolutions: &WorthQueryMergeResolutions::NONE,
    };
    Ok(match decide(application, phase, policies, drafting)? {
        Decided::AlreadyCurrent => WorthQueryPreviewOutcome::AlreadyCurrent,
        Decided::Conflicted(preview) | Decided::Shown(preview) | Decided::Clean(preview, _) => {
            WorthQueryPreviewOutcome::Preview(preview)
        }
    })
}

/// What merging `source` into `target` makes of the whole product once the
/// conflicts `resolutions` names are settled by the sides it chose. Nothing moves.
pub fn preview_resolved_merge<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    policies: &WorthQueryMergePolicies<Schema>,
    (target, source): (&ProductBranchObservation, &ProductBranchObservation),
    resolutions: &WorthQueryMergeResolutions,
) -> Result<WorthQueryPreviewOutcome, Denial> {
    let drafting = Drafting {
        target,
        source,
        patch: None,
        shown: &Projection::Whole,
        resolutions,
    };
    Ok(match decide(application, phase, policies, drafting)? {
        Decided::AlreadyCurrent => WorthQueryPreviewOutcome::AlreadyCurrent,
        Decided::Conflicted(preview) | Decided::Shown(preview) | Decided::Clean(preview, _) => {
            WorthQueryPreviewOutcome::Preview(preview)
        }
    })
}

/// The target's head about to record a merge of the source's.
pub fn merging_head(
    target: &ProductBranchObservation,
    source: &ProductBranchObservation,
) -> Result<ProductBranchObservation, Denial> {
    target
        .clone()
        .merging(source.clone())
        .map_err(Denial::Merge)
}

/// Merge `source` into `target` while `target` is still its branch's head.
/// `admitted` was decided for that head and this move.
pub fn merge_branch<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    scope: &WorthQueryRequestScope,
    policies: &WorthQueryMergePolicies<Schema>,
    (target, source, resolutions): (
        &ProductBranchObservation,
        &ProductBranchObservation,
        &WorthQueryMergeResolutions,
    ),
    admitted: &AdmittedReferenceMove,
) -> Result<WorthQueryMergeOutcome, Denial> {
    let drafting = Drafting {
        target,
        source,
        patch: None,
        shown: &Projection::Whole,
        resolutions,
    };
    let (merged, proposal) = match decide(application, phase, policies, drafting)? {
        Decided::AlreadyCurrent => return Ok(WorthQueryMergeOutcome::AlreadyCurrent),
        Decided::Conflicted(preview) | Decided::Shown(preview) => {
            return Ok(WorthQueryMergeOutcome::Conflicted(preview))
        }
        Decided::Clean(merged, proposal) => (merged, proposal),
    };
    let head = merging_head(target, source)?;
    let revision = publish_decided(application, phase, scope, head, admitted, proposal)?;
    Ok(WorthQueryMergeOutcome::Merged { revision, merged })
}

/// Publish a decided change as one commit of the head it was decided for. World
/// judges the admitted decision against the branch's protection as the head moves.
fn publish_decided<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    scope: &WorthQueryRequestScope,
    head: ProductBranchObservation,
    admitted: &AdmittedReferenceMove,
    proposal: ValidatedRelationalProposal,
) -> Result<u64, Denial> {
    let program = selected_program(application, phase, &head)?;
    let decided = admit_reference_move(application, head, admitted)?;
    let mut binding = application
        .inner
        .runtime
        .product_runtime_ref()
        .publication_binding(decided);
    if let Some(program) = &program {
        binding
            .retain_selected_program_source(program)
            .map_err(|_| Denial::ProgramMismatch)?;
    }
    let execution =
        phase.checked_execution_request_for(application.inner.runtime.product_runtime_ref())?;
    settlement::publish(application, &binding, proposal, scope, execution)
}

fn decide<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    policies: &WorthQueryMergePolicies<Schema>,
    drafting: Drafting<'_>,
) -> Result<Decided, Denial> {
    let Drafting {
        target,
        source,
        patch,
        shown,
        resolutions,
    } = drafting;
    let execution =
        &phase.checked_execution_request_for(application.inner.runtime.product_runtime_ref())?;
    let provider = application.inner.runtime.primary_provider_ref();
    let graph = provider.graph_ref();
    let layout = graph.layout_ref();
    if layout.declares_persistent_names() {
        return Err(Denial::NamingMergeNotYetAdmitted);
    }
    let program = |observed| selected_program(application, phase, observed);
    if program(target)? != program(source)? {
        return Err(Denial::ProgramMismatch);
    }
    let policies = policies.install(&layout)?;
    // What the schema and programs refuse is refused before the heads are compared:
    // to a caller shown part of the product, whether they are one commit is not
    // theirs to learn.
    let merges = patch.is_none();
    if merges && target.selected_commit() == source.selected_commit() {
        return Ok(Decided::AlreadyCurrent);
    }
    let port = home_world_ports(application).branch_port();
    let regions = MergeRegions::find(&port, execution, target, source)?;
    let mut bases = regions.bases().map(CompositeRuntimeWorldCommit::identity);
    if merges && bases.any(|base| base == source.selected_commit()) {
        return Ok(Decided::AlreadyCurrent);
    }
    let review = match merges && shown.is_whole() {
        true => Some(WorthQueryMergeReview::of(
            application,
            execution,
            (target, source),
        )?),
        false => None,
    };
    graph.with_runtime(execution, |runtime| {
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
        }
        .decide()
    })
}

impl DraftBasis<'_> {
    /// Draft the merge, and judge it where nothing in it conflicts.
    fn decide(&self) -> Result<Decided, Denial> {
        let draft = self.draft()?;
        let unchanged = match self.patch {
            Some(_) => draft.touched == 0,
            None => draft.source_unchanged,
        };
        let reported = draft.changes.len() + draft.conflicts.len();
        match classify_visible(self.shown.is_whole(), unchanged, reported) {
            VisibleAnswer::AlreadyCurrent => return Ok(Decided::AlreadyCurrent),
            VisibleAnswer::Decided => {}
        }
        let bases = self.regions.bases();
        let read = self.shown.is_whole().then(|| MergeWork {
            bases: bases.map(|base| *base.identity()).collect(),
            review: self.review,
            records: draft.touched,
            commits: self.regions.walked(),
        });
        let mut preview = WorthQueryMergePreview {
            changes: draft.changes,
            conflicts: draft.conflicts,
            read,
            authorization: None,
        };
        if !self.shown.is_whole() {
            return Ok(Decided::Shown(preview));
        }
        if !preview.conflicts.is_empty() {
            return Ok(Decided::Conflicted(preview));
        }
        let basis = self.target.basis().relational_basis();
        let batch = draft.intents.into_batch();
        match settlement::judge(self.runtime, self.execution, basis, batch)? {
            JudgedMerge::Admitted(proposal) => Ok(Decided::Clean(preview, proposal)),
            JudgedMerge::Violates(conflict) => {
                preview.conflicts.push(conflict);
                Ok(Decided::Conflicted(preview))
            }
        }
    }
}

/// The program a branch runs, where the Home rosters its programs.
fn selected_program<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    observed: &ProductBranchObservation,
) -> Result<
    Option<crate::domain_computation::primary_graph::WorthQuerySelectedProgramInspection>,
    Denial,
> {
    use crate::domain_computation::primary_graph::WorthQuerySelectedProgramInspectionDenial as Inspection;
    let branch = home_product_branch(observed.lifecycle_incarnation());
    let selected = application
        .on_branch(branch)
        .select(phase)
        .map_err(|_| Denial::Moved)?;
    match selected.inspect_selected_program() {
        Ok(program) => Ok(Some(program)),
        Err(Inspection::ProgramSupportUnavailable) => Ok(None),
        Err(_) => Err(Denial::RecordUnreadable),
    }
}
