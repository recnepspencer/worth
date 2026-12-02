//! Judging a merge's records by the target's rules, and publishing them once.
mod staging;
pub(super) use staging::{judge, refusal, stage_transaction, validate_transaction};

use std::collections::BTreeMap;

use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_attempt::facade::ports::{
    PredicatePreparationFactoryPort, PredicatePreparationOwner,
};
use worth_query_execution_attempt::facade::domain_computation::primary_graph::provider::application_attempt_state::commit_preparation::relational_commit::commit_execution::managed_views;
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::content::RelationalContentRecord;
use worth_relational::facade::history::CommitId;
use worth_relational::facade::identity::{EntityId, RelationId};
use worth_relational::facade::mvcc::ValidatedRelationalProposal;
use worth_relational::facade::transactions::CommitResult;
use worth_runtime_bridge::facade::BridgeLivePublicationWakes;
use worth_runtime_world::facade::WorldOpenAttemptRefusal;

use super::conflict::WorthQueryMergeConflict;
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::application_attempt::WorthQueryAdmittedApplicationEmissionBatch;
use crate::domain_computation::primary_graph::WorthQueryCommittedProductPublication;
use crate::domain_computation::execution_runtime::product_world::publication_denial::{
    WorthQueryProductPublicationDenial as PublicationDenial,
    WorthQueryProductPublicationOutcome as PublicationOutcome,
};
use crate::domain_computation::execution_runtime::product_world::{
    WorthQueryProductPublicationBinding, WorthQueryReservedProductPublicationReceipt,
};
use crate::domain_computation::primary_graph::application_contribution::advancement_denial;
use crate::domain_computation::primary_graph::product_operation::generated_materialization::durable_publication::{
    advance_open, prepare_and_execute_opened, OpenedAttempt,
};
use crate::domain_computation::primary_graph::product_operation::program_adoption::publication::preparation::{
    prepare_ordinary_without_signal, query_home_binding,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

/// Why the target's rules do not hold the merged records.
pub(super) enum JudgedMerge {
    Admitted(ValidatedRelationalProposal),
    Violates(WorthQueryMergeConflict),
}

pub(super) struct PreparedMerge {
    proposal: ValidatedRelationalProposal,
    predicate: Option<PredicatePreparationOwner>,
}

impl PreparedMerge {
    pub(super) fn new(proposal: ValidatedRelationalProposal) -> Self {
        Self {
            proposal,
            predicate: None,
        }
    }

    pub(super) fn retain_predicate(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        factory: Box<dyn PredicatePreparationFactoryPort>,
    ) -> Result<(), Denial> {
        let accepted = self
            .proposal
            .managed_source_preparation_metadata()
            .ok_or(Denial::NotAdmissible)?;
        self.predicate = Some(factory.promote(execution, accepted).map_err(|cause| {
            use worth_relational::facade::runtime::{
                DerivedRelationReadDenial, ManagedIndexSourcePreparationDenial,
            };
            match cause {
                ManagedIndexSourcePreparationDenial::Source(
                    DerivedRelationReadDenial::Request(cause),
                ) => Denial::Read(cause),
                _ => Denial::NotAdmissible,
            }
        })?);
        Ok(())
    }
}

/// Where content a change names is carried from.
#[derive(Clone, Copy)]
pub(super) enum ChangeContent<'a> {
    /// The other retained basis the change was drafted from.
    Retained(&'a AdmittedRelationalBranchBasis),
    /// Frames an archive delivered, ascending by identity.
    Transported(&'a [RelationalContentRecord]),
}

/// One published change: the target's new revision, the records it was given
/// identities for, the wakes its publication owes, and any coupled outputs
/// recomputed atomically in that commit.
pub(super) struct PublishedChange {
    pub(super) revision: u64,
    pub(super) created: CreatedRecords,
    pub(super) wakes: BridgeLivePublicationWakes,
    pub(super) recomputed: Vec<super::WorthQuerySettledOutput>,
}

/// The Native commit a publication made, and the identity assigned to each
/// creation by the key it was staged under.
#[derive(Default)]
pub(super) struct CreatedRecords {
    pub(super) commit: Option<CommitId>,
    pub(super) entities: BTreeMap<String, EntityId>,
    pub(super) relations: BTreeMap<String, RelationId>,
}

impl CreatedRecords {
    pub(super) fn of(result: &CommitResult) -> Self {
        let created = result.semantic_result();
        Self {
            commit: Some(created.receipt().commit_id),
            entities: created
                .created_entities()
                .iter()
                .map(|one| (one.key.client_key.clone(), one.assigned))
                .collect(),
            relations: created
                .created_relations()
                .iter()
                .map(|one| (one.key.client_key.clone(), one.assigned))
                .collect(),
        }
    }
}

/// Publish the judged records as one commit of the target, whose parents are
/// the binding's.
pub(super) fn publish<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    binding: &WorthQueryProductPublicationBinding,
    prepared: PreparedMerge,
    scope: &WorthQueryRequestScope,
    execution: ExecutionRequest<'_, '_>,
) -> Result<PublishedChange, Denial> {
    let provider = application.inner.runtime.primary_provider_ref();
    let before = binding.observation();
    let delivery = provider.reserve_application_commit_causality(&execution, before)?;
    let PreparedMerge {
        proposal,
        predicate,
    } = prepared;
    let reserve_receipt = |handle| {
        WorthQueryReservedProductPublicationReceipt::new(
            binding.root_identity(),
            handle,
            true,
            false,
            false,
        )
    };
    let prepare_views =
        |candidate: &_| managed_views::prepare(&execution, provider, binding, candidate);
    let (outcome, receipt, views) = if query_home_binding(binding).map_err(open_refusal)?.is_none()
    {
        let graph = provider.graph_ref();
        let candidate = graph
            .with_runtime(&execution, |runtime| {
                runtime.prepare_validated_proposal(&execution, proposal)
            })
            .map_err(|_| Denial::NotAdmissible)?;
        let views = prepare_views(&candidate);
        let ready = binding
            .prepare_relational_candidate(candidate, scope, true)
            .map_err(publication_refusal)?;
        let receipt = reserve_receipt(ready.unpublished_recovery_handle());
        (
            ready.execute(execution).map_err(publication_refusal)?,
            receipt,
            views,
        )
    } else {
        let control = binding.request_control(scope).ok_or_else(clock_mismatch)?;
        let pending =
            prepare_ordinary_without_signal(binding, &control, &execution).map_err(open_refusal)?;
        match advance_open(pending, binding, scope, &execution).map_err(open_refusal)? {
            OpenedAttempt::Retained(_) => return Err(Denial::Unsettled),
            OpenedAttempt::Opened(opened) => {
                let receipt = reserve_receipt(opened.unpublished_recovery_handle());
                let (outcome, views) = match prepare_and_execute_opened(
                    application,
                    binding,
                    opened,
                    &control,
                    scope,
                    execution,
                    proposal,
                    prepare_views,
                ) {
                    Ok((outcome, views)) => (
                        outcome.map_err(|no_effect| {
                            publication_refusal(PublicationDenial::Refused(no_effect))
                        })?,
                        views,
                    ),
                    Err((outcome, views)) => (outcome, views.flatten()),
                };
                (outcome, receipt, views)
            }
        }
    };
    match outcome {
        PublicationOutcome::Performed(performed) => {
            let performed = performed.consume();
            let revision = performed.new_product_head().reference_generation().get();
            let receipt = receipt.fill(performed, None);
            let movement = receipt.publication();
            let created = movement
                .component_results()
                .relational_commit_result()
                .map(CreatedRecords::of)
                .unwrap_or_default();
            if let Some(views) = views {
                views.apply(
                    movement.component_results().relational_commit_result(),
                    movement.commit().basis().relational_basis(),
                    &receipt,
                );
            }
            let publication = WorthQueryCommittedProductPublication::from_receipt(receipt);
            let notices = predicate
                .as_ref()
                .map(|owner| owner.publication_for(before, &publication));
            let emissions = WorthQueryAdmittedApplicationEmissionBatch::admit(Vec::new())
                .expect("a branch transfer emits no effects");
            let (_, wakes) = provider.enqueue_application_commit_causality(
                delivery,
                publication,
                emissions,
                notices,
            );
            Ok(PublishedChange {
                revision,
                created,
                wakes,
                recomputed: Vec::new(),
            })
        }
        PublicationOutcome::ProductUnpublished(_) => Err(Denial::Unsettled),
    }
}

pub(super) fn clock_mismatch() -> Denial {
    use crate::domain_computation::primary_graph::{
        WorthQueryAdvancementDenial as Advancement,
        WorthQueryManagedComputationResourceDenial as Resource,
    };
    Denial::Advancement(Advancement::Resource(Resource::ForeignAdmissionClock))
}

pub(super) fn publication_refusal(
    denial: PublicationDenial<worth_runtime_world::facade::NoEffectCompositePublication>,
) -> Denial {
    match denial {
        PublicationDenial::ClockMismatch => clock_mismatch(),
        PublicationDenial::Stopped(stop) => Denial::Advancement(advancement_denial(stop)),
        PublicationDenial::Refused(no_effect) => no_effect.cause().clone().into(),
    }
}

pub(super) fn open_refusal(refusal: WorldOpenAttemptRefusal) -> Denial {
    match refusal {
        WorldOpenAttemptRefusal::Reservation(no_effect) => no_effect.cause().clone().into(),
        WorldOpenAttemptRefusal::Durable(
            worth_runtime_world::facade::WorldDurableMediumDenial::Request(stop),
        ) => Denial::Advancement(advancement_denial(stop)),
        _ => Denial::Unsettled,
    }
}

/// Stage, couple (when declared families apply), validate, and publish a
/// decided settlement commit. `Err(())` means a post-merge invariant conflict
/// was appended to `preview`.
#[allow(clippy::too_many_arguments)]
pub(super) fn publish_staged<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &crate::domain_computation::primary_graph::WorthQueryAdvancementPhase<'_>,
    scope: &WorthQueryRequestScope,
    (target, source): (
        &worth_runtime_world::facade::ProductBranchObservation,
        &worth_runtime_world::facade::ProductBranchObservation,
    ),
    head: worth_runtime_world::facade::ProductBranchObservation,
    admitted: &worth_proof::AdmittedReferenceMove,
    (batch, naming): (
        Option<worth_relational::facade::transactions::WorkerIntentBatch>,
        Option<worth_relational::facade::lineage::CommitNamingPlan>,
    ),
    preview: &mut super::WorthQueryMergePreview,
    coupling: Option<&super::WorthQuerySettlementCouplingContext<'_, Schema>>,
) -> Result<Result<PublishedChange, ()>, Denial> {
    let execution =
        phase.checked_execution_request_for(application.inner.runtime.product_runtime_ref())?;
    let content = ChangeContent::Retained(source.basis().relational_basis());
    let coupling = coupling.filter(|ctx| !ctx.families.is_empty());
    let provider = application.inner.runtime.primary_provider_ref();
    let lane = coupling.map(|_| provider.application_branch_commit_lane(target));
    // Producer entry already takes the branch lane before entering the journal.
    let coordination = lane.as_ref().map(|lane| lane.enter());
    let publication = super::obligation_custody::lock_admitted(application, target, source)?;
    if let (Some(coupling), Some(coordination)) = (coupling, coordination.as_ref()) {
        let overlay = super::settlement_coupled::BatchKeyOverlay::from_batch(batch.as_ref());
        let basis = target.basis().relational_basis();
        let admitted_at = application
            .inner
            .settlement_admitted_at(basis.identity().branch_id())
            .ok();
        let transaction = provider.graph_ref().with_runtime(&execution, |runtime| {
            stage_transaction(
                runtime,
                &execution,
                (basis, content),
                (batch, naming),
                admitted_at,
            )
        })?;
        return match super::settlement_coupled::try_publish_coupled(
            application,
            phase,
            scope,
            target,
            head.clone(),
            admitted,
            transaction,
            &overlay,
            preview,
            coupling,
            publication.as_ref(),
            coordination,
        )? {
            super::settlement_coupled::CoupledSettlementResult::Published(published) => {
                Ok(Ok(published))
            }
            super::settlement_coupled::CoupledSettlementResult::Conflicted(violated) => {
                preview.conflicts.push(violated);
                Ok(Err(()))
            }
            super::settlement_coupled::CoupledSettlementResult::Uncoupled(transaction) => {
                match super::decision::validate_staged(
                    application,
                    &execution,
                    target,
                    transaction,
                )? {
                    Ok(prepared) => Ok(Ok(super::publish_decided(
                        application,
                        phase,
                        scope,
                        head,
                        admitted,
                        prepared,
                    )?)),
                    Err(violated) => {
                        preview.conflicts.push(violated);
                        Ok(Err(()))
                    }
                }
            }
        };
    }
    match super::decision::judge_change(
        application,
        &execution,
        (target, content),
        (batch, naming),
        true,
    )? {
        Ok(prepared) => Ok(Ok(super::publish_decided(
            application,
            phase,
            scope,
            head,
            admitted,
            prepared,
        )?)),
        Err(violated) => {
            preview.conflicts.push(violated);
            Ok(Err(()))
        }
    }
}
