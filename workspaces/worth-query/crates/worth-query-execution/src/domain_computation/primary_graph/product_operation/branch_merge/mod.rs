//! Diffing two commits of a Home, merging one branch into another, and picking or
//! reverting one commit.
//!
//! World answers for ancestry, Relational for what each commit touched and what
//! it holds, and `worth_merge_algebra` for what both sides' changes make.

mod archive_authoring;
mod archive_change;
mod archive_frontier;
mod archive_import;
pub(crate) mod archive_replay;
mod archive_source;
mod authorization_impact;
mod canonical_order;
mod change;
mod change_stream;
mod commit_patch;
mod conflict;
mod correspondence;
mod counters;
pub(super) mod custody;
mod decision;
mod declared_policies;
mod denial;
mod derived_touches;
mod describe;
mod diff;
mod disclosure;
mod display_serde;
mod draft;
pub(super) mod emergency_elevation;
mod entities;
mod entity_draft;
mod explained;
mod field_merge;
mod impact;
mod inspection;
mod intents;
mod naming;
pub(super) mod obligation_custody;
mod opened_sides;
mod outcome;
mod owned_restorations;
mod patch_edge;
mod patched_members;
mod policies;
mod readable;
mod recompute;
mod records;
mod regions;
mod relation_draft;
mod relation_payload;
mod relations;
mod removals;
mod resolution;
mod resolution_choice;
mod review;
mod review_packet;
mod review_packet_transport;
mod settled_outputs;
mod settlement;
mod settlement_coupled;
mod subject_reach;
mod workflows;

pub use archive_change::WorthQueryUnportableSource;
pub use archive_frontier::{admit_review_archive_frontier, archive_program_epoch};
pub use archive_import::{
    admit_review_archive_source, author_archived_commit, WorthQueryAdmittedArchiveSource,
    WorthQueryArchivedOrigin, WorthQueryImportedRecords, WorthQueryTransportedCommit,
};
pub use archive_source::{
    capture_review_archive_source, WorthQueryReviewArchiveFrontier, WorthQueryReviewArchiveSource,
};
pub use authorization_impact::{WorthQueryAuthorityChange, WorthQueryAuthorizationImpact};
pub use change::{WorthQueryNamingChange, WorthQueryRecordChange, WorthQuerySemanticChange};
pub use change_stream::{
    WorthQueryChangeCheckpoint, WorthQueryChangeStreamDenial, WorthQueryChangeStreamPage,
};
pub use commit_patch::{
    patch_branch, WorthQueryPatchOutcome, WorthQueryPatchParent, WorthQueryPatchUse,
    WorthQueryPatchedCommit,
};
pub use conflict::{
    WorthQueryConflictKind, WorthQueryConflictSubject, WorthQueryMergeConflict,
    WorthQueryMergedColumn, WorthQueryMergedEntity, WorthQueryViolatedRule,
};
pub use denial::WorthQueryBranchMergeDenial;
pub use derived_touches::WorthQueryDerivedOutput;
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
pub use impact::{
    merge_impact, WorthQueryImpactReads, WorthQueryImpactedRead, WorthQueryMergeImpact,
};
pub use inspection::{
    admit_inspection, inspect_edges, inspect_records, WorthQueryInspectedEdge,
    WorthQueryInspectedField, WorthQueryInspectedKey, WorthQueryInspectedKind,
    WorthQueryInspectedRecord, WorthQueryInspectedTarget, WorthQueryInspectedValue,
    WorthQueryInspection,
};
pub use obligation_custody::{branch_obligations_open, lock_branch_obligation_fence};
pub use outcome::{WorthQueryMergeOutcome, WorthQueryMergePreview, WorthQueryPreviewOutcome};
pub use policies::description::{
    DeclaredColumnOwner, DeclaredColumnPolicy, DeclaredColumnPolicySummary,
    DeclaredSetPolicySummary, MergePoliciesDescription,
};
pub use policies::{
    WorthQueryComparedValues, WorthQueryCustomPolicyIdentity, WorthQueryMergeComparator,
    WorthQueryMergePolicies, WorthQuerySetDiscipline,
};
pub use recompute::{affected_outputs, WorthQueryAffectedOutput, WorthQueryRecomputedFamily};
pub use resolution::{
    WorthQueryMergeResolutions, WorthQueryNamingResolutionPosture, WorthQueryResolvedSide,
    WorthQueryUnresolvableConflict,
};
pub use review::{InvalidMergeReview, WorthQueryMergeReview, WorthQueryMergeReviewMismatch};
pub use review_packet::{
    WorthQueryReviewDigest, WorthQueryReviewHeads, WorthQueryReviewPacket,
    WORTH_QUERY_REVIEW_PACKET_VERSION,
};
pub use review_packet_transport::WorthQueryTransportedReview;
pub use settled_outputs::settled_outputs;
pub use settlement_coupled::{
    publish_settlement_coupled, resume_pending_settlement, settlement_merge_publication_binding,
    WorthQueryCoupledSettlementFailure, WorthQuerySettledOutput, WorthQuerySettlementCoupledFamily,
    WorthQuerySettlementCouplingContext, WorthQueryUnpublishedSettlement,
};
pub use subject_reach::{
    touched_subjects, WorthQueryReachKey, WorthQueryTouchedSubject, WorthQueryTouchedSubjects,
    WorthQueryTouchingSides,
};
pub use worth_merge_algebra::reconciler::{ComparatorVerdict, ConcurrentRule, CustomPolicyLaws};
pub use worth_merge_algebra::{Sign, SignedDelta};

use worth_execution::ExecutionRequest;
use worth_proof::AdmittedReferenceMove;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    ProductPublicationBindingInternalPort as _, ProductRuntimeInternalPort as _,
};
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_bridge::facade::BridgeLivePublicationWakes;
use worth_runtime_world::facade::{CompositeRuntimeWorldCommit, ProductBranchObservation};

use self::decision::decide;
use self::disclosure::Projection;
use self::emergency_elevation::ElevationKinds;
use self::patch_edge::PatchEdge;
use self::regions::MergeRegions;
use self::settlement::{PreparedMerge, PublishedChange};
pub use resolution::WorthQueryResolutionKind;
pub use resolution_choice::{
    WorthQueryLifecycleResolution, WorthQueryRecordedResolution, WorthQueryRelationResolution,
    WorthQueryResolutionChoice,
};

use self::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::home_branch_catalog::admit_reference_move;
use crate::domain_computation::primary_graph::home_world_management::home_world_ports;
use {
    crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

/// One decided merge, ready to publish.
enum Decided {
    AlreadyCurrent,
    Conflicted(WorthQueryMergePreview),
    /// Only part of the product was read, so nothing can be published from it.
    Shown(WorthQueryMergePreview),
    Clean(WorthQueryMergePreview, PreparedMerge),
}

/// What one decision compares, and how much of it may be read.
struct Drafting<'a> {
    target: &'a ProductBranchObservation,
    source: &'a ProductBranchObservation,
    patch: Option<PatchEdge<'a>>,
    shown: &'a Projection,
    resolutions: &'a WorthQueryMergeResolutions,
    purpose: DraftPurpose,
}

/// What a draft is made for.
#[derive(Clone, Copy, Eq, PartialEq)]
enum DraftPurpose {
    /// Published: judged with every predicate it must hold.
    Settle,
    /// Shown: judged, and nothing is published.
    Preview,
    /// Read for the outputs a settled draft set aside, after its target moved
    /// on: never judged, since the head it was judged on is gone.
    Owed,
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
            elevation: &ElevationKinds::installed(application),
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
        purpose: DraftPurpose::Preview,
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
        purpose: DraftPurpose::Preview,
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
#[allow(clippy::too_many_arguments)]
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
    coupling: Option<&WorthQuerySettlementCouplingContext<'_, Schema>>,
) -> Result<(WorthQueryMergeOutcome, BridgeLivePublicationWakes), Denial> {
    let execution =
        phase.checked_execution_request_for(application.inner.runtime.product_runtime_ref())?;
    let _gesture = custody::lock_settled_gestures(application, &execution, target, source)?;
    let _aftermath = custody::lock_settled_aftermath(application, target, source)?;
    let drafting = Drafting {
        target,
        source,
        patch: None,
        shown: &Projection::Whole,
        resolutions,
        purpose: DraftPurpose::Settle,
    };
    let (mut merged, batch, naming) =
        match decision::classify(application, phase, policies, drafting)? {
            decision::StagedDecision::AlreadyCurrent => {
                return Ok((WorthQueryMergeOutcome::AlreadyCurrent, Default::default()))
            }
            decision::StagedDecision::Conflicted(preview)
            | decision::StagedDecision::Shown(preview) => {
                return Ok((
                    WorthQueryMergeOutcome::Conflicted(preview),
                    Default::default(),
                ))
            }
            decision::StagedDecision::Judge {
                preview,
                batch,
                naming,
            } => (preview, batch, naming),
        };
    let head = merging_head(target, source)?;
    match settlement::publish_staged(
        application,
        phase,
        scope,
        (target, source),
        head,
        admitted,
        (batch, naming),
        &mut merged,
        coupling,
    )? {
        Ok(published) => Ok((
            WorthQueryMergeOutcome::Merged {
                revision: published.revision,
                merged,
                recomputed: published.recomputed,
            },
            published.wakes,
        )),
        Err(()) => Ok((
            WorthQueryMergeOutcome::Conflicted(merged),
            Default::default(),
        )),
    }
}

/// Publish a decided change as one commit of the head it was decided for. World
/// judges the admitted decision against the branch's protection as the head moves.
fn publish_decided<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    scope: &WorthQueryRequestScope,
    head: ProductBranchObservation,
    admitted: &AdmittedReferenceMove,
    proposal: PreparedMerge,
) -> Result<PublishedChange, Denial> {
    let program = custody::selected_program(application, phase, &head)?;
    let decided = admit_reference_move(application, head, admitted)?;
    let mut binding = application
        .inner
        .runtime
        .product_runtime_ref()
        .publication_binding(decided);
    if let Some(program) = &program {
        binding
            .retain_selected_program_source(program)
            .map_err(|_| Denial::ProgramVersionMismatch)?;
    }
    let execution =
        phase.checked_execution_request_for(application.inner.runtime.product_runtime_ref())?;
    settlement::publish(application, &binding, proposal, scope, execution)
}

mod conflict_review_packet;
pub use conflict_review_packet::{
    WorthQueryConflictReviewDigest, WorthQueryConflictReviewPacket,
    WORTH_QUERY_CONFLICT_REVIEW_PACKET_VERSION, WORTH_QUERY_CONFLICT_REVIEW_PACKET_VERSION_TAG,
};
pub(super) mod rewind;
