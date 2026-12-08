//! All participants prepare against one Native candidate and one planned successor.
use super::*;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
pub(super) mod blobs;
mod completion;
pub(in super::super) use completion::{build_member_session, finish_group_origins_into};
pub mod support;
use super::durable_custody::QueryCandidatePreparationDenial as Denial;
use crate::domain_computation::primary_graph::provider::CoupledApplicationMember;
use crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial;
pub(super) use support::CoupledSupportPreparationDenial;
use worth_relational::facade::{
    mvcc::PreparedRelationalCommitCandidate, snapshots::SnapshotHandle,
};

pub(in super::super) enum CoupledSupportRoot<'a> {
    Application(&'a WorthQueryPrimaryGraphApplicationAttempt),
    Settlement(&'a [crate::domain_computation::primary_graph::provider::RetainedCandidateRead]),
}

pub(in super::super) fn prepare_members(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    provider: &WorthQueryPrimaryGraphProvider,
    root: CoupledSupportRoot<'_>,
    members: &mut [CoupledApplicationMember],
    candidate: &mut PreparedRelationalCommitCandidate,
    before: &SnapshotHandle,
    policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
) -> Result<(), Denial> {
    let root_empty = match root {
        CoupledSupportRoot::Application(attempt) => {
            attempt.candidate_read_support().is_empty() && attempt.coupled_after_own().is_none()
        }
        CoupledSupportRoot::Settlement(reads) => reads.is_empty(),
    };
    let complete = if members.is_empty() && root_empty {
        None
    } else {
        Some(
            candidate
                .pin_coupled_candidate(execution)
                .map_err(Denial::Native)?
                .expect("Native retained genuine coupled proposal read custody"),
        )
    };
    if let Some(complete) = &complete {
        match root {
            CoupledSupportRoot::Application(attempt) => {
                if attempt.coupled_after_own().is_some() {
                    let scope = attempt.affinity().operation_scope().scope();
                    let source = worth_relational::facade::identity::EntityId::new(
                        worth_relational::facade::identity::PartitionId::new(scope.partition_id()),
                        scope.local_slot(),
                        scope.generation(),
                    );
                    support::require(
                        execution, provider, attempt, before, complete, source, None, 0, members,
                    )
                    .map_err(Denial::CoupledSupport)?;
                }
                support::require_read_support(
                    execution,
                    provider,
                    support::RetainedReader::attempt(attempt),
                    before,
                    complete,
                    members,
                )
                .map_err(Denial::CoupledSupport)?;
            }
            CoupledSupportRoot::Settlement(reads) => {
                support::require_read_support(
                    execution,
                    provider,
                    support::RetainedReader::settlement(reads),
                    before,
                    complete,
                    members,
                )
                .map_err(Denial::CoupledSupport)?;
            }
        }
        for member in members.iter() {
            let source = member.source();
            let owned = member.owned.as_ref().expect("atomic group extraction");
            support::require(
                execution,
                provider,
                &owned.attempt,
                before,
                complete,
                source,
                owned
                    .commit
                    .as_ref()
                    .and_then(|prepared| prepared.rebase.as_ref()),
                member.position,
                members,
            )
            .map_err(Denial::CoupledSupport)?;
            support::require_read_support(
                execution,
                provider,
                support::RetainedReader::attempt(&owned.attempt),
                before,
                complete,
                members,
            )
            .map_err(Denial::CoupledSupport)?;
        }
    }
    // Publication finishes members in consumption order; a cycle has none.
    if let Err(cycle) =
        crate::domain_computation::primary_graph::provider::application_attempt_state::rank_consumption(
            members,
        )
    {
        return Err(Denial::CoupledSupport(
            CoupledSupportPreparationDenial::Changed(
                crate::domain_computation::WorthQueryInvariantExecutionFailure::coupled_consumption_cycle(
                    cycle.into_iter().map(|index| members[index].source()),
                ),
            ),
        ));
    }
    for member in members {
        let producer = member.producer_route().is_some();
        let owned = member.owned.as_mut().expect("atomic group extraction");
        let prepared = owned
            .commit
            .as_mut()
            .expect("member evidence admitted before candidate preparation");
        prepared.required =
            consumed_output::verify(execution, provider, &mut owned.attempt, before)
                .map_err(Denial::ConsumedOutput)?
                .required_prerequisites;
        managed_source::bind(execution, provider, before, &owned.attempt, candidate)
            .map_err(Denial::ManagedSource)?;
        prepared.witness = if producer {
            crate::domain_computation::primary_graph::output_lineage::PreparedNativeOutputWitness::prepare_roles(
                owned
                    .attempt
                    .native_publication_roles()
                    .map(|(role, posture, entity_name, _)| (role, posture, entity_name)),
                provider.graph.layout_ref(),
            )
            .map_err(Denial::OutputWitness)?
        } else {
            None
        };
        owned
            .attempt
            .reserve_coupled_dispatch(provider)
            .map_err(Denial::Dispatch)?;
        let request = owned.attempt.affinity().publication_request();
        if let Some(rebase) = prepared.rebase.take() {
            prepared.rebase = Some(provider.graph.with_runtime(execution, |runtime| rebase.prepare_candidate(
                candidate, runtime, before,
                crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StorageControl::new(policy, Some(request)),
            )).map_err(Denial::SourceFacts)?);
        }
    }
    Ok(())
}

pub(in super::super) fn prepare_lineage(
    provider: &WorthQueryPrimaryGraphProvider,
    members: &mut [CoupledApplicationMember],
    planned: &worth_runtime_world::facade::PlannedProductReferenceSuccessor,
) -> Result<(), WorthQueryOutputDemandDenial> {
    for member in members {
        let crate::domain_computation::primary_graph::provider::CoupledApplicationMemberKind::Producer { producer, .. } = &member.kind else { continue };
        let owned = member.owned.as_mut().expect("group owns writer");
        let prepared = owned.commit.as_mut().expect("group owns prepared evidence");
        if let Some(slot) = prepared.slot.as_ref()
            && slot.matches_planned_successor(
                owned.attempt.affinity().operation_scope(),
                owned
                    .attempt
                    .output_binding_type()
                    .expect("producer output binding"),
                owned.attempt.idempotency().source_partition_identity(),
                planned,
            )?
        {
            continue;
        }
        let mut slot =
            crate::domain_computation::primary_graph::output_lineage::prepare_output_lineage_slot(
                provider.graph.output_lineage_ref(),
                owned.attempt.affinity().operation_scope(),
                owned
                    .attempt
                    .output_binding_type()
                    .expect("producer output binding"),
                owned.attempt.idempotency().source_partition_identity(),
                planned,
            )?;
        if let Some(prior) = prepared.slot.take() {
            slot.retain_recovery_metadata(prior.into_recovery_metadata());
        } else {
            let mut source = owned
                .attempt
                .take_coupled_preparation()
                .expect("actual registered producer source and completed handler");
            slot.retain_native_prior_checkpoint(
                producer,
                source.completion.source().checkpoint_identity(),
            )?;
            slot.retain_coupled_completion(source.completion);
            slot.retain_completed_handler_facts(
                source
                    .handler
                    .take_completed_handler_facts()
                    .expect("actual handler completion"),
            );
            let (sealed, prior) = source.handler.take_sealed_computation();
            slot.retain_computation(sealed, prior);
            if let Some(proof) = source.handler.take_completed_decision_reuse() {
                slot.retain_completed_decision_reuse(proof);
            }
            if let Some(key) = source.handler.take_prepared_input_reuse_key() {
                slot.retain_prepared_input_reuse_key(key);
            }
        }
        prepared.slot = Some(slot);
    }
    Ok(())
}

pub(super) type CoupledEvidenceSlots = std::sync::Arc<
    worth_execution::ExecutionArray<
        std::sync::OnceLock<publication::WorthQueryPrimaryGraphCommittedApplication>,
    >,
>;
pub(super) fn prepare_evidence_slots(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    count: usize,
) -> Result<
    Option<CoupledEvidenceSlots>,
    crate::domain_computation::WorthQueryProviderSessionCommitStop,
> {
    if count == 0 {
        return Ok(None);
    }
    let mut slots = worth_execution::ExecutionRequestArrayBuilder::allocate(*execution, count)
        .map_err(slot_denial)?;
    for _ in 0..count {
        slots
            .push(std::sync::OnceLock::new())
            .map_err(slot_denial)?;
    }
    Ok(Some(std::sync::Arc::new(
        slots.seal().map_err(slot_denial)?,
    )))
}
fn slot_denial(
    cause: worth_execution::ExecutionRequestArrayDenial,
) -> crate::domain_computation::WorthQueryProviderSessionCommitStop {
    match cause {
        worth_execution::ExecutionRequestArrayDenial::Request(cause) => {
            publication_request_stop(cause)
        }
        worth_execution::ExecutionRequestArrayDenial::Allocation(cause) => {
            crate::domain_computation::WorthQueryProviderSessionCommitStop::PreEffectDenied(
                WorthQueryProviderSessionFailure::allocation_denied(
                    cause,
                    "coupled completion backing",
                ),
            )
        }
    }
}
pub(in super::super) fn prepare_settlement_emissions(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    members: &[CoupledApplicationMember],
) -> Result<
    Option<crate::domain_computation::primary_graph::application_attempt::WorthQueryAdmittedApplicationEmissionBatch>,
    crate::domain_computation::WorthQueryProviderSessionCommitStop,
>{
    if members.is_empty() {
        return Ok(None);
    }
    let batches = members.iter().map(|member| {
        member
            .owned
            .as_ref()
            .expect("extracted writer")
            .attempt
            .admitted_emissions()
    });
    crate::domain_computation::primary_graph::application_attempt::WorthQueryAdmittedApplicationEmissionBatch::combine(execution, batches).map(Some)
}

pub(super) fn prepare_emissions(execution: &worth_execution::ExecutionRequest<'_, '_>, root: &WorthQueryPrimaryGraphApplicationAttempt, members: &[CoupledApplicationMember]) -> Result<Option<crate::domain_computation::primary_graph::application_attempt::WorthQueryAdmittedApplicationEmissionBatch>, crate::domain_computation::WorthQueryProviderSessionCommitStop>{
    if members.is_empty() {
        return Ok(None);
    }
    let batches = std::iter::once(root.admitted_emissions()).chain(members.iter().map(|member| {
        member
            .owned
            .as_ref()
            .expect("extracted writer")
            .attempt
            .admitted_emissions()
    }));
    crate::domain_computation::primary_graph::application_attempt::WorthQueryAdmittedApplicationEmissionBatch::combine(execution, batches).map(Some)
}
