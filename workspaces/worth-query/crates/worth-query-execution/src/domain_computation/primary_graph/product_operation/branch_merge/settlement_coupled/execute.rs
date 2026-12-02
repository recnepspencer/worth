//! Single-commit execution of a settlement-coupled merge or directed patch.
use std::collections::BTreeMap;

use worth_execution::ExecutionRequest;
use worth_proof::AdmittedReferenceMove;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_attempt::facade::{
    ports::PrimaryGraphProviderInternalPort as _,
    primary_graph::provider::{
        invariant_execution::settlement_coupled_sources, WorthQuerySettlementPublicationDenial,
    },
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::{
    ports::ApplicationRuntimeCoreInternalPort as _,
    primary_graph::{
        application_attempt::coupled_outputs::DeclaredCoupledOutputDemands,
        application_contribution::CoupledApplicationAssembly,
        provider::{invariant_execution::WorthQuerySettlementCoupling, WorthQueryCoupledRoot},
    },
};
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::mvcc::BranchBoundRelationalTransaction;
use worth_runtime_world::facade::ProductBranchObservation;

use super::super::conflict::WorthQueryMergeConflict;
use super::super::outcome::WorthQueryMergePreview;
use super::super::settlement::{refusal, CreatedRecords, PublishedChange};
use super::super::WorthQueryBranchMergeDenial as Denial;
use super::families::{WorthQuerySettledOutput, WorthQuerySettlementCouplingContext};
use super::plan::{select_coupled_outputs, BatchKeyOverlay, PlannedCoupledOutput};
use super::{
    publish_settlement_coupled_with, settlement_merge_publication_binding,
    WorthQueryCoupledSettlementFailure,
};
use crate::domain_computation::primary_graph::home_branch_catalog::admit_reference_move;
use crate::domain_computation::primary_graph::home_environments::home_product_branch;
use crate::domain_computation::primary_graph::query_obligations::history::journal_publication::QueryObligationPublication;
use crate::domain_computation::primary_graph::{
    WorthQueryAdvancementPhase, WorthQueryPrimaryGraphApplicationRuntime,
};

/// Outcome of attempting to settle a staged transaction with coupled producers.
pub(in super::super) enum CoupledSettlementResult {
    /// Published atomically in one composite commit containing both authored
    /// changes and coupled producer outputs.
    Published(PublishedChange),
    /// No coupled outputs apply; caller validates and publishes the uncoupled
    /// transaction through the ordinary settlement path.
    Uncoupled(BranchBoundRelationalTransaction),
    /// Validation found a post-merge invariant or schema violation.
    Conflicted(WorthQueryMergeConflict),
}

/// Attempt atomic single-commit coupled settlement for `transaction` on `target`.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn try_publish_coupled<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    scope: &WorthQueryRequestScope,
    target: &ProductBranchObservation,
    head: ProductBranchObservation,
    admitted: &AdmittedReferenceMove,
    transaction: BranchBoundRelationalTransaction,
    overlay: &BatchKeyOverlay,
    preview: &WorthQueryMergePreview,
    coupling: &WorthQuerySettlementCouplingContext<'_, Schema>,
    publication: Option<&QueryObligationPublication<'_>>,
    coordination: &worth_query_execution_attempt::facade::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
) -> Result<CoupledSettlementResult, Denial> {
    let product = application.inner.runtime.product_runtime_ref();
    let execution = phase.checked_execution_request_for(product)?;
    let provider = application.inner.runtime.primary_provider_ref();
    let graph = provider.graph_ref();

    let sources = graph
        .with_runtime(&execution, |runtime| {
            settlement_coupled_sources(&execution, runtime, &transaction)
        })
        .map_err(|_| Denial::HistoryUnavailable)?;
    if sources.is_empty() {
        return Ok(CoupledSettlementResult::Uncoupled(transaction));
    }

    let planned = graph.with_runtime(&execution, |runtime| {
        select_coupled_outputs(
            application,
            &execution,
            runtime,
            target,
            overlay,
            preview,
            &sources,
            coupling.families,
        )
    })?;
    if planned.is_empty() {
        return Ok(CoupledSettlementResult::Uncoupled(transaction));
    }

    let admitted_head = admit_reference_move(application, head, admitted)?;
    let binding = settlement_merge_publication_binding(application, phase, admitted_head.clone())?;

    let target_branch = home_product_branch(target.lifecycle_incarnation());
    let selected = application
        .on_branch(target_branch)
        .select(phase)
        .map_err(|_| Denial::Moved)?;
    if selected.product().observation() != target {
        return Err(Denial::Moved);
    }

    let mut demands = DeclaredCoupledOutputDemands::default();
    for item in &planned {
        let captured = coupling.families[item.family_idx]
            .capture(&item.key)
            .ok_or(Denial::NotAdmissible)?;
        demands.values.push(captured);
    }

    let assembly = CoupledApplicationAssembly::new(
        phase,
        coordination,
        &application.inner,
        Some(application),
        Some(coupling.principal),
        selected.product(),
        scope,
        &demands,
        WorthQueryCoupledRoot::settlement(),
    );

    let moves = application
        .product_runtime()
        .reference_move_authority()
        .ok_or(Denial::NotAdmissible)?;
    let settle_coupling = provider
        .admit_settlement_coupling(&moves, admitted)
        .ok_or(Denial::NotAdmissible)?;
    let factory = provider.begin_predicate_preparation(&execution, target)?;
    let candidate = match provider.admit_settlement_coupled_candidate(
        &execution,
        transaction,
        settle_coupling,
        &admitted_head,
        &assembly,
        factory.as_deref(),
    ) {
        Ok(WorthQuerySettlementCoupling::Coupled(candidate)) => candidate,
        Ok(WorthQuerySettlementCoupling::Uncoupled { transaction, .. }) => {
            let _ = assembly.settle_settlement_writers(&execution, None, None);
            return Ok(CoupledSettlementResult::Uncoupled(transaction));
        }
        Err(failure) => {
            let _ = assembly.settle_settlement_writers(&execution, None, None);
            if let Some(error) = failure.relational_commit_error() {
                return refusal(error).map(CoupledSettlementResult::Conflicted);
            }
            return Err(Denial::NotAdmissible);
        }
    };
    let recomputed = settled_outputs(&planned, &candidate.coupled_output_routes());
    let predicate = match factory {
        Some(factory) => Some(
            candidate
                .promote_predicate(&execution, factory)
                .map_err(|cause| {
                    let _ = assembly.settle_settlement_writers(&execution, None, None);
                    map_predicate_denial(cause)
                })?
                .ok_or_else(|| {
                    let _ = assembly.settle_settlement_writers(&execution, None, None);
                    Denial::NotAdmissible
                })?,
        ),
        None => None,
    };

    let publish_execution = phase.checked_execution_request_for(product)?;
    match publish_settlement_coupled_with(
        application,
        &binding,
        coordination,
        candidate,
        predicate,
        scope,
        publish_execution,
        publication,
    ) {
        Ok(published) => {
            let _ =
                assembly.settle_settlement_writers(&execution, Some(&published.publication), None);
            let revision = published.publication.product_generation().get();
            let created = CreatedRecords::of(&published.committed);
            let wakes = coordination.take_deferred_publication_wakes();
            Ok(CoupledSettlementResult::Published(PublishedChange {
                revision,
                created,
                wakes,
                recomputed,
            }))
        }
        Err(WorthQueryCoupledSettlementFailure::Refused(denial)) => {
            let _ = assembly.settle_settlement_writers(&execution, None, None);
            Err(denial)
        }
        Err(WorthQueryCoupledSettlementFailure::PendingRecovery(denial)) => {
            let _ = assembly.settle_settlement_writers(&execution, None, None);
            if let WorthQuerySettlementPublicationDenial::PendingRecovery { completion, .. } =
                denial
                && let Some(published) = completion.take()
            {
                let revision = published.publication.product_generation().get();
                let created = CreatedRecords::of(&published.committed);
                let wakes = coordination.take_deferred_publication_wakes();
                return Ok(CoupledSettlementResult::Published(PublishedChange {
                    revision,
                    created,
                    wakes,
                    recomputed,
                }));
            }
            Err(Denial::Unsettled)
        }
        Err(WorthQueryCoupledSettlementFailure::WorldUnpublished(_)) => {
            let _ = assembly.settle_settlement_writers(&execution, None, None);
            Err(Denial::Unsettled)
        }
    }
}

fn settled_outputs(
    planned: &[PlannedCoupledOutput],
    ran_routes: &[(&str, worth_relational::facade::identity::EntityId)],
) -> Vec<WorthQuerySettledOutput> {
    let by_route: BTreeMap<_, _> = planned
        .iter()
        .map(|item| ((item.family, item.source), item))
        .collect();
    let mut outputs = Vec::with_capacity(ran_routes.len());
    for &(family, source) in ran_routes {
        if let Some(item) = by_route.get(&(family, source)) {
            let entry = WorthQuerySettledOutput {
                family: item.family,
                source: item.source,
                key: item.key.clone(),
            };
            if !outputs.contains(&entry) {
                outputs.push(entry);
            }
        }
    }
    outputs
}

fn map_predicate_denial(
    cause: worth_relational::facade::runtime::ManagedIndexSourcePreparationDenial,
) -> Denial {
    use worth_relational::facade::runtime::{
        DerivedRelationReadDenial, ManagedIndexSourcePreparationDenial,
    };
    match cause {
        ManagedIndexSourcePreparationDenial::Source(DerivedRelationReadDenial::Request(cause)) => {
            Denial::Read(cause)
        }
        _ => Denial::NotAdmissible,
    }
}
