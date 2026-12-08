//! One personal workspace undo or redo step of an application branch.
//!
//! World moves the branch's reference along its own first-parent line and
//! authors no commit. Before it moves, the step passes the custody a merge or
//! a fast-forward of the branch passes, through the same owners: no live
//! modal gesture, no outbound dispatch awaiting completion, no open recovery
//! claim, and no open Query obligation. An undo also never passes back over a
//! commit that sent an external effect or holds committed aftermath. Every
//! fence is held until the step is installed, and the step then signals the
//! product's publication pulse, as adopting a root does.
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_bridge::facade::BridgeLivePublicationWakes;
use worth_runtime_world::facade::{
    CompositeMergeBaseDenial, ProductBranchNavigationDenial, ProductBranchObservation,
    ProductNavigationPrincipal, RuntimeWorldServiceDenial,
};

use super::branch_merge::{custody, obligation_custody, rewind, WorthQueryBranchMergeDenial};

use {
    crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

/// Commits a step target lookup may walk: one step spans one modal group.
const STEP_COMMITS: std::num::NonZeroUsize = std::num::NonZeroUsize::MAX;

/// Why a workspace step did not move. Every variant leaves the head as it was,
/// except [`ProductBranchNavigationDenial::RecoveryRequired`] inside
/// `Navigation`, which World completes on reopen.
#[derive(Debug)]
pub enum WorthQueryWorkspaceStepDenial {
    /// The branch's custody refuses the step: a live gesture, an unsettled
    /// dispatch or claim, an open obligation, or an undo over a commit that
    /// sent an external effect or holds committed aftermath.
    Custody(WorthQueryBranchMergeDenial),
    /// The target is not a commit on the head's first-parent line.
    Target(RuntimeWorldServiceDenial<CompositeMergeBaseDenial>),
    Navigation(ProductBranchNavigationDenial),
    Decision(worth_runtime_world::facade::RuntimeWorldReferenceDenial),
}

worth_query_admission::query_denial_report!(
    WorthQueryWorkspaceStepDenial, "query.execution.workspace_step", "The workspace step was refused.",
    match {
        Self::Custody(cause) => (from cause),
        Self::Target(_) => (InvalidInput),
        Self::Navigation(cause) => (from cause),
        Self::Decision(cause) => (from cause),
    }
);

/// This World's commit `ordinal` as a step target on `head`'s first-parent
/// line: an ancestor (undo) or a retained descendant (redo).
pub fn observe_workspace_step<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    head: &ProductBranchObservation,
    ordinal: u64,
) -> Result<ProductBranchObservation, WorthQueryWorkspaceStepDenial> {
    use WorthQueryWorkspaceStepDenial as Denial;
    let execution = phase
        .checked_execution_request_for(&application.inner.product_runtime)
        .map_err(|cause| Denial::Custody(cause.into()))?;
    application
        .inner
        .product_runtime
        .owner_ref()
        .branch_port()
        .observe_recorded_step(&execution, head, ordinal, STEP_COMMITS)
        .map_err(Denial::Target)
}

/// Admit stepping `head` to `target` without moving it: the barrier a toolbar
/// shows before the user asks.
pub fn admit_workspace_step<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    head: &ProductBranchObservation,
    target: &ProductBranchObservation,
) -> Result<(), WorthQueryWorkspaceStepDenial> {
    let execution = phase
        .checked_execution_request_for(&application.inner.product_runtime)
        .map_err(|cause| WorthQueryWorkspaceStepDenial::Custody(cause.into()))?;
    let _gestures = custody::lock_settled_gestures(application, &execution, head, head)
        .map_err(WorthQueryWorkspaceStepDenial::Custody)?;
    held_effect_custody(application, &execution, head, head, target)
        .map(drop)
        .map_err(WorthQueryWorkspaceStepDenial::Custody)
}

/// Serialize navigation and redo pin reconciliation with branch commits.
pub fn with_workspace_branch_custody<Schema: ApplicationSchema, R>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: crate::facade::product::WorthQueryProductBranch,
    body: impl FnOnce() -> R,
) -> R {
    let lane = application
        .inner
        .primary_provider
        .application_branch_commit_lane_for_occurrence(branch.occurrence());
    let _turn = lane.enter();
    body()
}

/// Inspect a cursor without waiting for a move already holding its branch.
pub fn with_workspace_cursor_custody<Schema: ApplicationSchema, R>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: crate::facade::product::WorthQueryProductBranch,
    body: impl FnOnce(bool) -> R,
) -> R {
    let lane = application
        .inner
        .primary_provider
        .application_branch_commit_lane_for_occurrence(branch.occurrence());
    let custody = lane.try_enter();
    body(custody.is_some())
}

/// Step `head` to `target`, holding the branch's custody until World has
/// installed the moved head. Returns the moved head.
pub fn step_workspace<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    head: &ProductBranchObservation,
    target: &ProductBranchObservation,
    principal: ProductNavigationPrincipal,
) -> Result<(ProductBranchObservation, BridgeLivePublicationWakes), WorthQueryWorkspaceStepDenial> {
    select_retained(
        application,
        phase,
        head,
        head,
        target,
        Selection::Step(Some(principal)),
    )
    .map_err(|denial| *denial)
}

/// Install the exact reviewed candidate, keeping the target reference and the
/// candidate's two parents. The caller holds the three branch turns.
pub fn select_reviewed_merge<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    (target, source, candidate): (
        &ProductBranchObservation,
        &ProductBranchObservation,
        &ProductBranchObservation,
    ),
    admitted: &worth_proof::AdmittedReferenceMove,
) -> Result<(ProductBranchObservation, BridgeLivePublicationWakes), WorthQueryWorkspaceStepDenial> {
    use WorthQueryWorkspaceStepDenial as Denial;
    let execution = phase
        .checked_execution_request_for(&application.inner.product_runtime)
        .map_err(|cause| Denial::Custody(cause.into()))?;
    let port = application.inner.product_runtime.owner_ref().branch_port();
    let selected = port
        .observe_redo_step(
            &execution,
            target,
            candidate.selected_commit(),
            STEP_COMMITS,
        )
        .map_err(Denial::Target)?;
    if selected.merged_source() != Some(source.selected_commit()) {
        return Err(Denial::Navigation(
            ProductBranchNavigationDenial::NotOnFirstParentLine,
        ));
    }
    let admitted = port
        .admit_reference_move(target.clone(), admitted)
        .map_err(Denial::Decision)?;
    select_retained(
        application,
        phase,
        &admitted,
        source,
        &selected,
        Selection::Step(None),
    )
    .map_err(|denial| *denial)
}

/// Install a gesture's exact forward head on its parent. The caller holds the
/// parent and fork's commit turns and has decided the move from that parent.
pub fn select_workspace_gesture<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    (parent, candidate): (ProductBranchObservation, &ProductBranchObservation),
    admitted: &worth_proof::AdmittedReferenceMove,
    label: &str,
) -> Result<
    (ProductBranchObservation, BridgeLivePublicationWakes),
    Box<WorthQueryWorkspaceStepDenial>,
> {
    let parent = application
        .inner
        .product_runtime
        .owner_ref()
        .branch_port()
        .admit_reference_move(parent, admitted)
        .map_err(WorthQueryWorkspaceStepDenial::Decision)?;
    select_retained(
        application,
        phase,
        &parent,
        candidate,
        candidate,
        Selection::Gesture(label),
    )
}

enum Selection<'a> {
    Step(Option<ProductNavigationPrincipal>),
    Gesture(&'a str),
}

fn select_retained<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    head: &ProductBranchObservation,
    source: &ProductBranchObservation,
    target: &ProductBranchObservation,
    selection: Selection<'_>,
) -> Result<
    (ProductBranchObservation, BridgeLivePublicationWakes),
    Box<WorthQueryWorkspaceStepDenial>,
> {
    use WorthQueryWorkspaceStepDenial as Denial;
    let execution = phase
        .checked_execution_request_for(&application.inner.product_runtime)
        .map_err(|cause| Denial::Custody(cause.into()))?;
    let _gestures = match selection {
        Selection::Step(_) => Some(
            custody::lock_settled_gestures(application, &execution, head, source)
                .map_err(Denial::Custody)?,
        ),
        Selection::Gesture(_) => {
            // This operation settles its gesture. Other gestures on the same
            // parent keep their original CAS and become stale if this one lands.
            super::branch_merge::emergency_elevation::check_root_advance(
                application,
                &execution,
                head,
                target,
            )
            .map_err(Denial::Custody)?;
            None
        }
    };
    let custody = held_effect_custody(application, &execution, head, source, target)
        .map_err(Denial::Custody)?;
    let live = application.inner.primary_provider.live_delivery_ref();
    let delivery = live
        .reserve(&execution, head)
        .map_err(|cause| Denial::Custody(cause.into()))?;
    let port = application.inner.product_runtime.owner_ref().branch_port();
    let moved = match selection {
        Selection::Step(principal) => port.navigate_workspace(&execution, head, target, principal),
        Selection::Gesture(label) => port.adopt_workspace_gesture(&execution, head, target, label),
    }
    .map_err(Denial::Navigation)?;
    let before = head
        .basis()
        .relational_basis()
        .descriptor()
        .reference()
        .target();
    let after = moved
        .basis()
        .relational_basis()
        .descriptor()
        .reference()
        .target();
    if before != after {
        application
            .inner
            .primary_provider
            .graph_ref()
            .source_owner_ref()
            .invalidation_owner
            .detach_branch_image(moved.basis().relational_basis().descriptor().branch_id());
    }
    crate::domain_computation::execution_runtime::product_world::commit_pulse::note_publication();
    let wakes = live.enqueue_navigation(delivery, moved.clone());
    drop(custody);
    Ok((moved, wakes))
}

/// The effect fences a step holds: aftermath claims and obligations.
type HeldEffectCustody<'a> = (
    std::sync::MutexGuard<'a, ()>,
    Option<
        crate::domain_computation::primary_graph::query_obligations::history::journal_publication::QueryObligationPublication<'a>,
    >,
);

fn held_effect_custody<'a, Schema: ApplicationSchema>(
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    head: &ProductBranchObservation,
    source: &ProductBranchObservation,
    target: &ProductBranchObservation,
) -> Result<HeldEffectCustody<'a>, WorthQueryBranchMergeDenial> {
    let in_flight = [head, source].into_iter().any(|branch| {
        application
            .inner
            .primary_provider
            .has_outstanding_dispatch_for_branch(branch.lifecycle_incarnation())
    });
    custody::admit_settled_dispatches(in_flight)?;
    let aftermath = custody::lock_settled_aftermath(
        &application.inner.aftermath.recovery_handles,
        &application.inner.aftermath.dispatch_journal,
        head,
        source,
    )?;
    let obligations = obligation_custody::lock_admitted(application, execution, head, source)?;
    let rewinding = target.selected_commit().ordinal() < head.selected_commit().ordinal();
    if rewinding {
        rewind::admit_rewind(application, execution, target, head)?;
    }
    Ok((aftermath, obligations))
}
