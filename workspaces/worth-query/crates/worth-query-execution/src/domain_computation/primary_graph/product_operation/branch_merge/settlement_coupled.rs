//! Atomic publication of a settlement-coupled merge commit (InMemory and Directory).
//!
//! Couples the validated merge body and all assembled producer members into one
//! World commit, runs final read-support qualification and lineage reservation
//! pre-effect, settles every member atomically via pending publication custody,
//! and flushes durable accepted-output records on Directory Homes.
mod court_doors_for_test;
mod execute;
mod families;
mod plan;

pub(super) use execute::{try_publish_coupled, CoupledSettlementResult};
pub use families::{
    resume_pending_settlement, WorthQuerySettledOutput, WorthQuerySettlementCoupledFamily,
    WorthQuerySettlementCouplingContext,
};

use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_query::derived_view::{
    PredicatePreparationOwner, PredicatePreparationRetirement,
};
use worth_query_execution_attempt::facade::domain_computation::primary_graph::provider::invariant_execution::WorthQuerySettlementCoupledCandidate;
use worth_query_execution_attempt::facade::domain_computation::primary_graph::provider::{
    WorthQueryPreparedSettlementCommit, WorthQueryPublishedSettlement, WorthQueryReservedSettlementCommit,
    WorthQuerySettlementPublicationDenial,
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;

use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;

use super::settlement::{clock_mismatch, open_refusal, publication_refusal};
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::query_obligations::history::journal_publication::QueryObligationPublication;
use crate::domain_computation::execution_runtime::product_world::publication_denial::{
    WorthQueryProductPublicationDenial as PublicationDenial,
    WorthQueryProductPublicationOutcome as PublicationOutcome,
};
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding;
use crate::domain_computation::primary_graph::product_operation::generated_materialization::durable_publication::{
    advance_open, execute_durable, OpenedAttempt,
};
use crate::domain_computation::primary_graph::product_operation::program_adoption::publication::preparation::{
    prepare_ordinary_without_signal, query_home_binding,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

/// A coupled settlement can return exact World recovery custody, with the
/// corresponding pre-effect Query writers still reserved.
#[derive(Debug)]
pub enum WorthQueryCoupledSettlementFailure {
    Refused(Denial),
    WorldUnpublished(Box<WorthQueryUnpublishedSettlement>),
    PendingRecovery(WorthQuerySettlementPublicationDenial),
}

impl From<Denial> for WorthQueryCoupledSettlementFailure {
    fn from(denial: Denial) -> Self {
        Self::Refused(denial)
    }
}

#[must_use = "recover the retained settlement or explicitly settle its World custody"]
pub struct WorthQueryUnpublishedSettlement {
    effects: worth_runtime_world::facade::ProductUnpublishedOwnerEffects,
    query: WorthQueryReservedSettlementCommit,
}

impl std::fmt::Debug for WorthQueryUnpublishedSettlement {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryUnpublishedSettlement")
            .field("effects", &self.effects)
            .finish_non_exhaustive()
    }
}

impl WorthQueryUnpublishedSettlement {
    pub fn into_parts(
        self,
    ) -> (
        worth_runtime_world::facade::ProductUnpublishedOwnerEffects,
        WorthQueryReservedSettlementCommit,
    ) {
        (self.effects, self.query)
    }
}

/// Bind an admitted incoming merge to the target's selected publication program.
pub fn settlement_merge_publication_binding<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<
        '_,
    >,
    admitted_head: worth_runtime_world::facade::ProductBranchObservation,
) -> Result<WorthQueryProductPublicationBinding, Denial> {
    use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
    let program = super::custody::selected_program(application, phase, &admitted_head)?;
    let mut binding = application
        .inner
        .product_runtime
        .publication_binding(admitted_head);
    if let Some(program) = &program {
        binding
            .retain_selected_program_source(program)
            .map_err(|_| Denial::ProgramVersionMismatch)?;
    }
    Ok(binding)
}

/// Publish a validated settlement-coupled candidate and all of its coupled
/// producer members atomically as one commit of `binding`'s target branch.
///
/// Pre-effect qualification releases every reservation on refusal. After World
/// commits, the group settles in consumption order and delivers its wakes.
#[allow(clippy::too_many_arguments)]
pub fn publish_settlement_coupled<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    binding: &WorthQueryProductPublicationBinding,
    coordination: &worth_query_execution_attempt::facade::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
    candidate: WorthQuerySettlementCoupledCandidate,
    predicate: Option<PredicatePreparationOwner>,
    scope: &WorthQueryRequestScope,
    execution: ExecutionRequest<'_, '_>,
) -> Result<WorthQueryPublishedSettlement, WorthQueryCoupledSettlementFailure> {
    publish_settlement_coupled_with(
        application,
        binding,
        coordination,
        candidate,
        predicate,
        scope,
        execution,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn publish_settlement_coupled_with<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    binding: &WorthQueryProductPublicationBinding,
    coordination: &worth_query_execution_attempt::facade::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
    candidate: WorthQuerySettlementCoupledCandidate,
    predicate: Option<PredicatePreparationOwner>,
    scope: &WorthQueryRequestScope,
    execution: ExecutionRequest<'_, '_>,
    publication: Option<&QueryObligationPublication<'_>>,
) -> Result<WorthQueryPublishedSettlement, WorthQueryCoupledSettlementFailure> {
    if !coordination.admits(binding.observation()) {
        return Err(Denial::NotAdmissible.into());
    }
    let provider = &application.inner.primary_provider;
    let allocation = execution.allocation_policy();
    let (proposal, prepared) = WorthQueryPreparedSettlementCommit::prepare(
        &execution, provider, binding, candidate, predicate, allocation,
    )
    .map_err(map_settlement_denial)?;

    let qualify = |proposal| {
        let candidate = provider
            .graph_ref()
            .with_runtime(&execution, |runtime| {
                runtime.prepare_validated_proposal(&execution, proposal)
            })
            .map_err(|_| Denial::NotAdmissible)?;
        prepared
            .prepare_candidate(&execution, provider, binding, candidate, allocation)
            .map_err(map_settlement_denial)
    };

    let (outcome, reserved) = if query_home_binding(binding).map_err(open_refusal)?.is_none() {
        let (candidate, qualified) = qualify(proposal)?;
        let ready = binding
            .prepare_relational_candidate(candidate, scope, true)
            .map_err(publication_refusal)?;
        let mut reserved = qualified
            .prepare_lineage(provider, ready.planned_successor(), binding)
            .map_err(map_settlement_denial)?;
        let ready = match reserved.take_blob_promotion() {
            Some(promotion) => ready.with_blob_promotion(promotion),
            None => ready,
        };
        (
            ready.execute(execution).map_err(publication_refusal)?,
            reserved,
        )
    } else {
        let control = binding.request_control(scope).ok_or_else(clock_mismatch)?;
        let pending =
            prepare_ordinary_without_signal(binding, &control, &execution).map_err(open_refusal)?;
        let proposal = pending
            .bind_unsubmitted_query_proposal(proposal)
            .map_err(|_| Denial::NotAdmissible)?;
        let (candidate, qualified) = qualify(proposal)?;
        let mut reserved = qualified
            .prepare_lineage(provider, &pending.planned_successor(), binding)
            .map_err(map_settlement_denial)?;
        let rows = reserved
            .prepare_durable_group(&execution, &pending.reserved_commit_identity())
            .map_err(map_settlement_denial)?;
        let support = if rows.is_empty() {
            None
        } else {
            Some(
                application
                    .installed_program_support()
                    .ok_or(Denial::NotAdmissible)?,
            )
        };
        let pending = if support.is_some() {
            pending.require_acknowledged_open()
        } else {
            pending
        };
        let opened =
            match advance_open(pending, binding, scope, &execution).map_err(open_refusal)? {
                OpenedAttempt::Retained(effects) => return Err(unpublished(effects, reserved)),
                OpenedAttempt::Opened(opened) => opened,
            };
        if let Some(support) = support {
            let recorded = match publication {
                Some(driver) => support
                    .lifecycle()
                    .record_prepared_settlement_outputs_with(driver, &execution, rows),
                None => support
                    .lifecycle()
                    .record_prepared_settlement_outputs(&execution, rows),
            };
            if recorded.is_err() {
                return Err(unpublished(opened.retain(), reserved));
            }
        }
        let ready = match opened.complete_native_preparation(candidate, &execution) {
            Ok(ready) => ready,
            Err(refused) => match refused.into_open().refuse_before_native_effect() {
                Ok(()) => return Err(Denial::NotAdmissible.into()),
                Err(effects) => return Err(unpublished(effects, reserved)),
            },
        };
        let ready = match reserved.take_blob_promotion() {
            Some(promotion) => ready.with_blob_promotion(promotion),
            None => ready,
        };
        let outcome = execute_durable(
            binding.publication().clone(),
            ready,
            &control,
            scope,
            execution,
        )
        .map_err(|no_effect| publication_refusal(PublicationDenial::Refused(no_effect)))?;
        (outcome, reserved)
    };

    match outcome {
        PublicationOutcome::Performed(performed) => {
            let published = PredicatePreparationRetirement::in_branch(coordination, |retired| {
                reserved.finish_performed(&execution, provider, performed, retired)
            })
            .map_err(map_settlement_denial)?;
            let _ = application
                .inner
                .flush_pending_coupled_outputs_with(&execution, publication);
            Ok(published)
        }
        PublicationOutcome::ProductUnpublished(effects) => Err(unpublished(effects, reserved)),
    }
}

fn unpublished(
    effects: worth_runtime_world::facade::ProductUnpublishedOwnerEffects,
    query: WorthQueryReservedSettlementCommit,
) -> WorthQueryCoupledSettlementFailure {
    WorthQueryCoupledSettlementFailure::WorldUnpublished(Box::new(
        WorthQueryUnpublishedSettlement { effects, query },
    ))
}

fn map_settlement_denial(
    denial: WorthQuerySettlementPublicationDenial,
) -> WorthQueryCoupledSettlementFailure {
    match denial {
        WorthQuerySettlementPublicationDenial::PreEffect(_)
        | WorthQuerySettlementPublicationDenial::Stopped(_) => Denial::NotAdmissible.into(),
        WorthQuerySettlementPublicationDenial::PendingRecovery { .. }
        | WorthQuerySettlementPublicationDenial::ForeignPerformed(_) => {
            WorthQueryCoupledSettlementFailure::PendingRecovery(denial)
        }
    }
}
