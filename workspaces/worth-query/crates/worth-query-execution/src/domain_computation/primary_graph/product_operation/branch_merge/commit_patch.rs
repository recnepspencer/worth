//! Picking one commit's change onto a branch, and reverting one a branch holds.
use worth_proof::AdmittedReferenceMove;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_world::facade::{
    DirectedPatchDenial, PatchDirection, PatchStanding, PatchStandingReport,
    ProductBranchObservation, RetainedDirectedPatch, RuntimeWorldServiceDenial,
};

use super::disclosure::Projection;
use super::emergency_elevation::ElevationKinds;
use super::patch_edge::PatchEdge;
use super::regions::WALKED_COMMITS;
use super::WorthQueryBranchMergeDenial as Denial;
use super::{
    decision, settlement, DraftPurpose, Drafting, WorthQueryMergePolicies, WorthQueryMergePreview,
    WorthQueryMergeResolutions, WorthQuerySettledOutput, WorthQuerySettlementCouplingContext,
};

use {
    crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

/// Which parent a commit's change is taken against.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryPatchParent {
    /// The only one the commit has.
    Single,
    /// The parent of this index. A merge has two: 0 is what its branch was at,
    /// and 1 what was merged into it.
    Mainline(u8),
}

impl WorthQueryPatchParent {
    const fn named(self) -> Option<u8> {
        match self {
            Self::Single => None,
            Self::Mainline(index) => Some(index),
        }
    }
}

/// The commit whose change is used, and the parent it is taken against.
#[derive(Clone, Copy, Debug)]
pub struct WorthQueryPatchedCommit<'a> {
    pub commit: &'a ProductBranchObservation,
    pub parent: WorthQueryPatchParent,
}

/// What to do with the change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryPatchUse {
    /// Apply it where the target does not hold it. `redundant` applies it once
    /// more where the target does.
    Pick { redundant: bool },
    /// Undo it where the target holds it.
    Revert,
}

#[derive(Debug)]
pub enum WorthQueryPatchOutcome {
    /// The target holds the change already, or it changed nothing.
    AlreadyApplied,
    /// Nothing was published.
    Conflicted(WorthQueryMergePreview),
    /// One commit of the target, which names the change it used.
    Applied {
        revision: u64,
        patched: WorthQueryMergePreview,
        /// Outputs recomputed atomically inside this single settlement commit.
        recomputed: Vec<WorthQuerySettledOutput>,
    },
}

/// Pick or revert one commit's change on `target` while it is still its branch's
/// head. `admitted` was decided for that head and a merge of it.
#[allow(clippy::too_many_arguments)]
pub fn patch_branch<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    scope: &WorthQueryRequestScope,
    policies: &WorthQueryMergePolicies<Schema>,
    target: &ProductBranchObservation,
    (patched, usage): (WorthQueryPatchedCommit<'_>, WorthQueryPatchUse),
    admitted: &AdmittedReferenceMove,
    coupling: Option<&WorthQuerySettlementCouplingContext<'_, Schema>>,
) -> Result<(WorthQueryPatchOutcome, super::BridgeLivePublicationWakes), Denial> {
    let _aftermath = (usage == WorthQueryPatchUse::Revert)
        .then(|| {
            super::custody::lock_settled_aftermath(
                &application.inner.aftermath.recovery_handles,
                &application.inner.aftermath.dispatch_journal,
                target,
                patched.commit,
            )
        })
        .transpose()?;
    let execution = phase.checked_execution_request_for(&application.inner.product_runtime)?;
    {
        let lane = application
            .inner
            .primary_provider
            .application_branch_commit_lane(target);
        let _coordination = lane.enter();
        let _custody = super::obligation_custody::lock_admitted(
            application,
            &execution,
            target,
            patched.commit,
        )?;
    }
    let Some((patch, standing)) = edge(application, phase, target, patched, usage)? else {
        return Ok((WorthQueryPatchOutcome::AlreadyApplied, Default::default()));
    };
    let Some(direction) = direction(usage, standing.standing())? else {
        return Ok((WorthQueryPatchOutcome::AlreadyApplied, Default::default()));
    };
    let drafting = Drafting {
        target,
        source: patched.commit,
        patch: Some(PatchEdge {
            patch: &patch,
            direction,
            held: standing.held(),
        }),
        shown: &Projection::Whole,
        resolutions: &WorthQueryMergeResolutions::NONE,
        purpose: DraftPurpose::Settle,
    };
    let (mut preview, batch, naming) =
        match decision::classify(application, phase, policies, drafting)? {
            decision::StagedDecision::AlreadyCurrent if usage == WorthQueryPatchUse::Revert => {
                return Err(Denial::EmptyPatch)
            }
            decision::StagedDecision::AlreadyCurrent => {
                return Ok((WorthQueryPatchOutcome::AlreadyApplied, Default::default()))
            }
            decision::StagedDecision::Conflicted(preview)
            | decision::StagedDecision::Shown(preview) => {
                return Ok((
                    WorthQueryPatchOutcome::Conflicted(preview),
                    Default::default(),
                ))
            }
            decision::StagedDecision::Judge {
                preview,
                batch,
                naming,
            } => (preview, batch, naming),
        };
    let head = target
        .clone()
        .using_patch(patched.commit.clone(), patch.edge(), direction)
        .map_err(Denial::Merge)?;
    match settlement::publish_staged(
        application,
        phase,
        scope,
        (target, patched.commit),
        head,
        admitted,
        (batch, naming),
        &mut preview,
        coupling,
    )? {
        Ok(published) => Ok((
            WorthQueryPatchOutcome::Applied {
                revision: published.revision,
                patched: preview,
                recomputed: published.recomputed,
            },
            published.wakes,
        )),
        Err(()) => Ok((
            WorthQueryPatchOutcome::Conflicted(preview),
            Default::default(),
        )),
    }
}

/// The change, and how the target stands to it. A commit with no parent is what
/// every branch of its Home descends from, so there is nothing of it to pick.
pub(super) fn edge<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    target: &ProductBranchObservation,
    patched: WorthQueryPatchedCommit<'_>,
    usage: WorthQueryPatchUse,
) -> Result<Option<(RetainedDirectedPatch, PatchStandingReport)>, Denial> {
    let execution = &phase.checked_execution_request_for(&application.inner.product_runtime)?;
    let port = application.inner.product_runtime.owner_ref().branch_port();
    let named = patched.parent.named();
    let patch = match port.directed_patch(execution, patched.commit, named, WALKED_COMMITS) {
        Ok(patch) => patch,
        Err(RuntimeWorldServiceDenial::Denied(DirectedPatchDenial::RootCommit))
            if matches!(usage, WorthQueryPatchUse::Pick { .. }) =>
        {
            return Ok(None)
        }
        Err(cause) => return Err(cause.into()),
    };
    ElevationKinds::installed(application).check_ranges(
        application,
        execution,
        std::slice::from_ref(patch.range()),
    )?;
    let edge = (patched.commit, patch.parent());
    let standing = port.patch_standing(execution, target, edge, WALKED_COMMITS)?;
    Ok(Some((patch, standing)))
}

/// What the target's standing makes of the request. Nothing to do is no refusal,
/// and half a change is never done or undone.
fn direction(
    usage: WorthQueryPatchUse,
    standing: PatchStanding,
) -> Result<Option<PatchDirection>, Denial> {
    use PatchStanding as Standing;
    use WorthQueryPatchUse as Use;
    Ok(match (usage, standing) {
        (_, Standing::Mixed) => return Err(Denial::PartlyCompensated),
        (Use::Pick { .. }, Standing::Empty) => None,
        (Use::Revert, Standing::Empty) => return Err(Denial::EmptyPatch),
        (Use::Pick { .. }, Standing::Absent) => Some(PatchDirection::Forward),
        (Use::Pick { redundant: false }, Standing::Active) => None,
        // What was undone, or is asked for again, is authored again: its own
        // events are already spent here.
        (Use::Pick { redundant: true }, Standing::Active)
        | (Use::Pick { .. }, Standing::Compensated) => Some(PatchDirection::Reapply),
        (Use::Revert, Standing::Active) => Some(PatchDirection::Compensate),
        (Use::Revert, Standing::Absent) => return Err(Denial::PatchNotApplied),
        (Use::Revert, Standing::Compensated) => return Err(Denial::AlreadyCompensated),
    })
}
