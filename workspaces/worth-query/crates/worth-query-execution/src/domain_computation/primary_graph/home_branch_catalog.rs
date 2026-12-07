//! Host's entrance to the branches, tags and protection its World owns.
use super::home_environments::{
    create_copied_branch, drive_creation, home_branch_observation,
    WorthQueryEnvironmentBranchDenial,
};
use super::home_world_management::{
    fork_home_retained_branch, home_world_ports, WorthQueryRetainedBranchForkDenial,
};
use crate::basis::WorthQueryProductBranch;
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductBranchCreationOutcome;
use {crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime, worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase};
use std::num::NonZeroUsize;
use worth_execution::ExecutionRequest;
use worth_proof::{
    AdmittedReferenceMove, ReferenceMoveDecision, ReferenceMoveKind, ReferenceMoveScope,
};
use worth_query_declaration::facade::application_query::HistoryRefValue;
use worth_query_execution_query::facade::domain_computation::primary_graph::application_query::history::occurrence_reference;

use worth_query_execution_runtime::facade::ports::{
    ProductBranchInternalPort as _, ProductRuntimeInternalPort as _,
};
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_world::facade::{
    CompositeCommitIdentity, CompositeMergeBaseDenial, ProductBranchCreationIntent,
    ProductBranchCreationPlans, ProductBranchIncarnation, ProductBranchObservation,
    RelationalBranchCreationPlan, RuntimeWorldBranchAdmissionDenial,
    RuntimeWorldCancellationSource, RuntimeWorldReferenceDenial, RuntimeWorldServiceDenial,
    SignalBranchCreationPlan, WorldDurableMediumDenial,
};

const LOOKUP_PAGE: NonZeroUsize = NonZeroUsize::new(128).unwrap();

#[derive(Debug)]
pub enum WorthQueryBranchCatalogDenial {
    Creation(WorthQueryEnvironmentBranchDenial),
    RetainedFork(WorthQueryRetainedBranchForkDenial),
    Observation(RuntimeWorldServiceDenial<RuntimeWorldBranchAdmissionDenial>),
    /// The branch does not retain the revision or commit asked for.
    HistoryUnavailable,
    /// The commit is in no history it was looked for in.
    NotAnAncestor,
    /// World could not issue an opaque history occurrence reference.
    OccurrenceReference(Box<RuntimeWorldServiceDenial<WorldDurableMediumDenial>>),
    Reference(RuntimeWorldReferenceDenial),
    Ancestry(RuntimeWorldServiceDenial<CompositeMergeBaseDenial>),
}

worth_query_admission::query_denial_report!(
    WorthQueryBranchCatalogDenial,
    "query.host.branch_catalog", "The Home's branch operation was refused.",
    match {
        Self::Creation(cause) => (from cause),
        Self::RetainedFork(cause) => (from cause),
        Self::Observation(cause) => (from cause),
        Self::HistoryUnavailable | Self::NotAnAncestor => (NotFound),
        Self::OccurrenceReference(cause) => (from cause.as_ref()),
        Self::Reference(cause) => (from cause),
        Self::Ancestry(cause) => (from cause),
    }
);

impl From<RuntimeWorldReferenceDenial> for WorthQueryBranchCatalogDenial {
    fn from(cause: RuntimeWorldReferenceDenial) -> Self {
        Self::Reference(cause)
    }
}

type Denial = WorthQueryBranchCatalogDenial;

/// Create the branch `name` from the head of `source`.
pub fn create_named_branch<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    phase: &WorthQueryAdvancementPhase<'_>,
    execution: &ExecutionRequest<'_, '_>,
    source: WorthQueryProductBranch,
    name: &str,
) -> Result<ProductBranchIncarnation, Denial> {
    create_copied_branch(
        phase,
        execution,
        application
            .branches()
            .fork(source)
            .with_reusable_name(name.to_owned())
            .components(|owners| owners.fork_relational().fork_signal()),
    )
    .map_err(Denial::Creation)
}

/// Fork review records while sharing the target's exact Signal point. A
/// reviewed application merge can then select the candidate on the target.
pub fn create_review_branch<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    phase: &WorthQueryAdvancementPhase<'_>,
    execution: &ExecutionRequest<'_, '_>,
    source: WorthQueryProductBranch,
    name: &str,
) -> Result<ProductBranchIncarnation, Denial> {
    create_copied_branch(
        phase,
        execution,
        application
            .branches()
            .fork(source)
            .with_reusable_name(name.to_owned())
            .components(|owners| owners.fork_relational().reuse_exact_signal_basis()),
    )
    .map_err(Denial::Creation)
}

/// Create the branch `name` at an earlier revision its source still retains.
pub fn create_retained_branch<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    phase: &WorthQueryAdvancementPhase<'_>,
    execution: &ExecutionRequest<'_, '_>,
    source: &ProductBranchObservation,
    name: &str,
) -> Result<ProductBranchIncarnation, Denial> {
    use WorthQueryEnvironmentBranchDenial as Branch;
    let ordinal = application
        .inner
        .product_runtime
        .reserve_public_branch_ordinal()
        .map_err(Denial::Observation)?;
    let plans = ProductBranchCreationPlans::new(
        RelationalBranchCreationPlan::ForkExact {
            target: worth_relational::facade::history::BranchId(format!(
                "query-product-{ordinal}-relational"
            )),
        },
        SignalBranchCreationPlan::ForkExact {
            target: worth_signal::facade::branch::validate_signal_branch_name(format!(
                "query-product-{ordinal}-signal"
            ))
            .map_err(|_| Denial::Creation(Branch::NoEffect))?,
        },
    );
    let intent = ProductBranchCreationIntent::from_source(name.to_owned(), plans)
        .map_err(|_| Denial::Creation(Branch::NoEffect))?;
    let cancellation = RuntimeWorldCancellationSource::new();
    let created = fork_home_retained_branch(
        application,
        execution,
        source,
        intent,
        &cancellation.token(),
    )
    .map_err(Denial::RetainedFork)?;
    match created {
        WorthQueryProductBranchCreationOutcome::Performed(branch) => {
            Ok(branch.lifecycle_incarnation())
        }
        WorthQueryProductBranchCreationOutcome::ProductUnpublished(recovery) => {
            drive_creation(phase, execution, recovery).map_err(Denial::Creation)
        }
        WorthQueryProductBranchCreationOutcome::NoEffect(_)
        | WorthQueryProductBranchCreationOutcome::ReleasedOriginal(_) => {
            Err(Denial::Creation(Branch::NoEffect))
        }
    }
}

/// The head `branch` had at `revision`, while its history is retained.
pub fn observe_branch_revision<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    branch: WorthQueryProductBranch,
    revision: u64,
) -> Result<ProductBranchObservation, Denial> {
    let head = home_branch_observation(application, branch).map_err(Denial::Observation)?;
    if head.reference_generation().get() == revision {
        return Ok(head);
    }
    let port = home_world_ports(application).branch_port();
    match port.observe_mainline_revision(execution, &head, revision) {
        Ok(observed) => return Ok(observed),
        Err(RuntimeWorldServiceDenial::Denied(CompositeMergeBaseDenial::HistoryUnavailable)) => {
            // A retirement splice can remove a jump's landing point while
            // retaining the requested revision. Consult the retained edges.
        }
        Err(cause) => return Err(Denial::Ancestry(cause)),
    }
    find_in_ancestry(application, execution, branch, |observed| {
        Ok(observed.reference_generation().get() == revision)
    })
}

/// The head `branch` had when the disclosed commit was its head.
pub fn resolve_history_reference<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    branch: WorthQueryProductBranch,
    reference: HistoryRefValue,
) -> Result<ProductBranchObservation, Denial> {
    find_in_ancestry(application, execution, branch, |observed| {
        Ok(disclose_head(application, execution, observed)? == reference)
    })
}

/// The head `branch` had when this commit was its head.
pub fn observe_branch_commit<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    branch: WorthQueryProductBranch,
    commit: &CompositeCommitIdentity,
) -> Result<ProductBranchObservation, Denial> {
    find_in_ancestry(application, execution, branch, |observed| {
        Ok(observed.selected_commit() == commit)
    })
}

/// A commit `head` descends from, by whichever parents.
pub fn observe_ancestor<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    head: &ProductBranchObservation,
    commit: &CompositeCommitIdentity,
) -> Result<ProductBranchObservation, Denial> {
    home_world_ports(application)
        .branch_port()
        .observe_ancestor(execution, head, commit)
        .map_err(|cause| match cause {
            RuntimeWorldServiceDenial::Denied(CompositeMergeBaseDenial::EmptyIntersection) => {
                Denial::NotAnAncestor
            }
            cause => Denial::Ancestry(cause),
        })
}

/// Every maximal common ancestor of two commits.
pub fn merge_bases<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    one: &ProductBranchObservation,
    other: &ProductBranchObservation,
) -> Result<Vec<CompositeCommitIdentity>, Denial> {
    let bases = home_world_ports(application)
        .branch_port()
        .merge_bases(execution, one, other)
        .map_err(Denial::Ancestry)?;
    Ok(bases.commits().map(|base| *base.identity()).collect())
}

/// The value an observed head's commit is disclosed as.
pub fn disclose_head<S>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    observed: &ProductBranchObservation,
) -> Result<HistoryRefValue, Denial> {
    disclose(application, execution, observed.selected_commit())
}

/// The value the commit a tag was cut from is disclosed as.
pub fn disclose_tagged<S>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    tag: &ProductBranchObservation,
) -> Result<HistoryRefValue, Denial> {
    let tagged = tag.parent_commit().ok_or(Denial::HistoryUnavailable)?;
    disclose(application, execution, tagged)
}

fn disclose<S>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    commit: &CompositeCommitIdentity,
) -> Result<HistoryRefValue, Denial> {
    occurrence_reference(
        &home_world_ports(application).history_custody_port(),
        execution,
        commit,
    )
    .map_err(|cause| Denial::OccurrenceReference(Box::new(cause)))
}

/// Visit `branch`'s history from its head, along first parents, while `visit`
/// asks for more, to the branch's first commit or the base retirement removed.
/// A walk that stops short of those, at a commit a
/// retirement in flight fences, or at one it cannot read, is
/// `HistoryUnavailable`: it never answers as if it had read what it did not.
pub fn walk_branch_history<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    branch: WorthQueryProductBranch,
    mut visit: impl FnMut(&ProductBranchObservation) -> Result<bool, Denial>,
) -> Result<(), Denial> {
    let port = home_world_ports(application).observation_port();
    let mut page = port
        .trace_product_branch_ancestry(execution, branch.occurrence(), Some(LOOKUP_PAGE))
        .map_err(Denial::Observation)?;
    loop {
        for index in 0..page.visited_count() {
            let observed = match port.observe_product_branch_history_entry(&page, index) {
                Ok(observed) => observed,
                // A visited commit that cannot be read leaves a gap: the walk
                // did not read the branch to where it asked.
                Err(RuntimeWorldServiceDenial::Denied(
                    RuntimeWorldBranchAdmissionDenial::HistoryEntryUnavailable,
                )) => return Err(Denial::HistoryUnavailable),
                Err(cause) => return Err(Denial::Observation(cause)),
            };
            if !visit(&observed)? {
                return Ok(());
            }
        }
        if page.is_complete() || page.visited_count() == 0 {
            return Ok(());
        }
        // A retirement still in flight fences what lies past it: unread, and
        // perhaps still readable later. The walk did not reach its end.
        if page.stops_at_retiring_history() {
            return Err(Denial::HistoryUnavailable);
        }
        // Retirement already removed the base: retained history ends here.
        if page.stops_at_retired_base() {
            return Ok(());
        }
        // A parent that was readable when the page ended and is not now was
        // fenced since: what lies past it was not read.
        page = match port.continue_product_branch_ancestry(execution, &page, Some(LOOKUP_PAGE)) {
            Ok(page) => page,
            Err(RuntimeWorldServiceDenial::Denied(
                RuntimeWorldBranchAdmissionDenial::HistoryEntryUnavailable,
            )) => return Err(Denial::HistoryUnavailable),
            Err(cause) => return Err(Denial::Observation(cause)),
        };
    }
}

fn find_in_ancestry<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    branch: WorthQueryProductBranch,
    mut accepts: impl FnMut(&ProductBranchObservation) -> Result<bool, Denial>,
) -> Result<ProductBranchObservation, Denial> {
    let port = home_world_ports(application).observation_port();
    let mut page = port
        .trace_product_branch_ancestry(execution, branch.occurrence(), Some(LOOKUP_PAGE))
        .map_err(Denial::Observation)?;
    loop {
        for index in 0..page.visited_count() {
            let observed = port
                .observe_product_branch_history_entry(&page, index)
                .map_err(Denial::Observation)?;
            if accepts(&observed)? {
                return Ok(observed);
            }
        }
        if page.is_complete() || page.visited_count() == 0 {
            return Err(Denial::HistoryUnavailable);
        }
        // A parent retirement removed, or one a retirement in flight fences,
        // is history this lookup cannot read.
        page = match port.continue_product_branch_ancestry(execution, &page, Some(LOOKUP_PAGE)) {
            Ok(page) => page,
            Err(RuntimeWorldServiceDenial::Denied(
                RuntimeWorldBranchAdmissionDenial::HistoryEntryUnavailable,
            )) => return Err(Denial::HistoryUnavailable),
            Err(cause) => return Err(Denial::Observation(cause)),
        };
    }
}

/// What a decision about moving `target` must be made for, with its abilities
/// decided on `authority`.
pub fn reference_move_scope<S>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    target: &ProductBranchObservation,
    authority: &ProductBranchObservation,
    kind: ReferenceMoveKind,
) -> Result<ReferenceMoveScope, Denial> {
    Ok(home_world_ports(application)
        .branch_port()
        .reference_move_scope(target, authority, kind)?)
}

/// Decide a move whose abilities the caller has just established.
pub fn decide_reference_move<S>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    decision: ReferenceMoveDecision,
) -> AdmittedReferenceMove {
    application
        .inner
        .product_runtime
        .decide_reference_move(decision)
}

/// Bind a decision to the head it was made for.
pub fn admit_reference_move<S>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    target: ProductBranchObservation,
    admitted: &AdmittedReferenceMove,
) -> Result<ProductBranchObservation, Denial> {
    Ok(home_world_ports(application)
        .branch_port()
        .admit_reference_move(target, admitted)?)
}
