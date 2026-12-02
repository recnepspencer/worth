//! Atomic publication of a settlement-coupled merge commit (InMemory and Directory).
//!
//! Couples the validated merge body and all assembled producer members into one
//! World commit, runs final read-support qualification and lineage reservation
//! pre-effect, settles every member atomically via pending publication custody,
//! and flushes durable accepted-output records on Directory Homes.
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_query::derived_view::{
    PredicatePreparationOwner, PredicatePreparationRetirement,
};
use worth_query_execution_attempt::facade::domain_computation::primary_graph::provider::invariant_execution::WorthQuerySettlementCoupledCandidate;
use worth_query_execution_attempt::facade::domain_computation::primary_graph::provider::{
    WorthQueryPreparedSettlementCommit, WorthQueryPublishedSettlement,
    WorthQuerySettlementPublicationDenial,
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;

use super::settlement::{clock_mismatch, open_refusal, publication_refusal};
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::execution_runtime::product_world::publication_denial::{
    WorthQueryProductPublicationDenial as PublicationDenial,
    WorthQueryProductPublicationOutcome as PublicationOutcome,
};
use crate::domain_computation::execution_runtime::product_world::{
    WorthQueryProductPublicationBinding, WorthQueryReservedProductPublicationReceipt,
};
use crate::domain_computation::primary_graph::product_operation::generated_materialization::durable_publication::{
    advance_open, execute_durable, OpenedAttempt,
};
use crate::domain_computation::primary_graph::product_operation::program_adoption::publication::preparation::{
    bind_opened_proposal, complete_opened_native, prepare_ordinary_without_signal,
    query_home_binding,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

/// Publish a validated settlement-coupled candidate and all of its coupled
/// producer members atomically as one commit of `binding`'s target branch.
///
/// Works identically across InMemory and Directory Homes:
/// - Pre-effect refusal (read-support mismatch, consumption cycle, correspondence
///   mismatch, World open/reservation refusal) leaves the target head unchanged
///   and releases all reservations, snapshots, and extracted member attempts.
/// - On World commit, all coupled members settle in consumption order through
///   settlement-rooted pending publication custody, making their outputs
///   immediately fresh (`Clean`) with honest settlement lineage, and durable
///   Homes flush every member's accepted-output record before returning.
#[allow(clippy::too_many_arguments)]
pub fn publish_settlement_coupled<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    binding: &WorthQueryProductPublicationBinding,
    candidate: WorthQuerySettlementCoupledCandidate,
    predicate: Option<PredicatePreparationOwner>,
    scope: &WorthQueryRequestScope,
    execution: ExecutionRequest<'_, '_>,
) -> Result<WorthQueryPublishedSettlement, Denial> {
    if binding.observation().merged_source().is_none() {
        return Err(Denial::NotAdmissible);
    }
    let provider = application.inner.runtime.primary_provider_ref();
    let allocation = execution.allocation_policy();
    let (proposal, mut prepared) = WorthQueryPreparedSettlementCommit::prepare(
        &execution, provider, binding, candidate, predicate, allocation,
    )
    .map_err(map_settlement_denial)?;

    let reserve_receipt = |handle| {
        WorthQueryReservedProductPublicationReceipt::new(
            binding.root_identity(),
            handle,
            true,
            false,
            false,
        )
    };

    let (outcome, receipt) = if query_home_binding(binding).map_err(open_refusal)?.is_none() {
        let graph = provider.graph_ref();
        let mut native_candidate = graph
            .with_runtime(&execution, |runtime| {
                runtime.prepare_validated_proposal(&execution, proposal)
            })
            .map_err(|_| Denial::NotAdmissible)?;
        prepared
            .prepare_candidate(
                &execution,
                provider,
                binding,
                &mut native_candidate,
                allocation,
            )
            .map_err(map_settlement_denial)?;
        let ready = binding
            .prepare_relational_candidate(native_candidate, scope, true)
            .map_err(publication_refusal)?;
        prepared
            .prepare_lineage(provider, ready.planned_successor())
            .map_err(map_settlement_denial)?;
        let receipt = reserve_receipt(ready.unpublished_recovery_handle());
        (
            ready.execute(execution).map_err(publication_refusal)?,
            receipt,
        )
    } else {
        let control = binding.request_control(scope).ok_or_else(clock_mismatch)?;
        let pending =
            prepare_ordinary_without_signal(binding, &control, &execution).map_err(open_refusal)?;
        match advance_open(pending, binding, scope, &execution).map_err(open_refusal)? {
            OpenedAttempt::Retained(_) => return Err(Denial::Unsettled),
            OpenedAttempt::Opened(opened) => {
                let receipt = reserve_receipt(opened.unpublished_recovery_handle());
                let (query_prep, bound) = match bind_opened_proposal(opened, proposal) {
                    Ok(pair) => pair,
                    Err(refused) => {
                        let _ = refused.into_open().retain();
                        return Err(Denial::Unsettled);
                    }
                };
                let graph = provider.graph_ref();
                let mut native_candidate = match graph.with_runtime(&execution, |runtime| {
                    runtime.prepare_validated_proposal(&execution, bound)
                }) {
                    Ok(candidate) => candidate,
                    Err(_) => {
                        let _ = query_prep.retain();
                        return Err(Denial::Unsettled);
                    }
                };
                if let Err(denial) = prepared.prepare_candidate(
                    &execution,
                    provider,
                    binding,
                    &mut native_candidate,
                    allocation,
                ) {
                    let _ = query_prep.retain();
                    return Err(map_settlement_denial(denial));
                }
                let ready = match complete_opened_native(query_prep, native_candidate, &execution) {
                    Ok(ready) => ready,
                    Err(refused) => {
                        let _ = refused.into_open().retain();
                        return Err(Denial::Unsettled);
                    }
                };
                if let Err(denial) = prepared.prepare_lineage(provider, ready.planned_successor()) {
                    let _ = ready.cancel();
                    return Err(map_settlement_denial(denial));
                }
                let outcome = execute_durable(
                    binding.publication().clone(),
                    ready,
                    &control,
                    scope,
                    execution,
                )
                .map_err(|no_effect| publication_refusal(PublicationDenial::Refused(no_effect)))?;
                (outcome, receipt)
            }
        }
    };

    match outcome {
        PublicationOutcome::Performed(performed) => {
            let receipt = receipt.fill(performed.consume(), None);
            let mut retired = PredicatePreparationRetirement::default();
            let published = prepared
                .finish_performed(&execution, provider, receipt, &mut retired)
                .map_err(map_settlement_denial)?;
            drop(retired);
            // Flush durable accepted-output records on Directory Homes so cold
            // reopen restores Query output lineage with exact parity.
            application
                .inner
                .flush_pending_coupled_outputs(&execution)
                .map_err(|_| Denial::Unsettled)?;
            Ok(published)
        }
        PublicationOutcome::ProductUnpublished(_) => Err(Denial::Unsettled),
    }
}

fn map_settlement_denial(denial: WorthQuerySettlementPublicationDenial) -> Denial {
    match denial {
        WorthQuerySettlementPublicationDenial::PreEffect(_) => Denial::NotAdmissible,
        WorthQuerySettlementPublicationDenial::Stopped(_) => Denial::NotAdmissible,
        WorthQuerySettlementPublicationDenial::PendingRecovery(_) => Denial::Unsettled,
    }
}
