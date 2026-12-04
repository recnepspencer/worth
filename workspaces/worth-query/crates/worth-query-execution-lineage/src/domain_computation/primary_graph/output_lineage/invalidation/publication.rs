use std::sync::Arc;

use worth_relational::facade::mvcc::CompanionPreflightStop;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;

use crate::domain_computation::primary_graph::provider::RebaseVerificationFailure;
use crate::domain_computation::primary_graph::provider::WorthQueryPrimaryGraphCommittedApplication;

use super::super::RecordedSettlementIdentity;
use super::super::WorthQueryApplicationOutputLineage;
use super::SettlementRegistration;
use super::SourceInvalidationOwner;
use worth_query_execution_contracts::facade::FullVerificationReason;
use worth_query_execution_contracts::facade::SettlementRegistrationStop;

/// Both performed and stable publications retain the same exact upstream
/// identities through the invalidation owner's admitted ordered set. The set
/// is created empty here and never shared while it grows.
pub fn collect_consumed_output_upstream<'a>(
    consumed_outputs: impl IntoIterator<
        Item = &'a crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence,
    >,
) -> Result<im::OrdSet<Arc<RecordedSettlementIdentity>>, CompanionPreflightStop> {
    let mut upstream = im::OrdSet::new();
    for consumed in consumed_outputs {
        upstream.insert(Arc::clone(consumed.identity()));
    }
    Ok(upstream)
}

impl super::super::PreparedOutputLineageSlot {
    /// Record the performed output and install its postings before releasing
    /// the settlement it displaced.
    pub fn settle_published_output(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        owner: &SourceInvalidationOwner,
        lineage: &super::super::SharedOutputLineage,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        application: &mut WorthQueryPrimaryGraphCommittedApplication,
        consumed: Arc<[crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence]>,
        prerequisites: Option<crate::domain_computation::primary_graph::application_output_demand::PreparedPrerequisiteClaims>,
    ) {
        let recorded = self.record(application, Arc::clone(&consumed));
        let identity = recorded.identity;
        application.retain_exact_output_settlement(Arc::clone(&identity));
        let work_membership = prerequisites
            .as_ref()
            .and_then(|claims| claims.work_membership());
        let superseded = prerequisites.map(|claims| claims.publish(Arc::clone(&identity)));
        let result = register_completed(
            execution,
            owner,
            application,
            recorded.computation_source,
            recorded.computation_registration,
            &consumed,
            runtime,
            snapshot,
            Arc::clone(&identity),
            work_membership.clone(),
            recorded
                .output_witness
                .as_ref()
                .and_then(|witness| witness.get()),
        );
        if let Err(reason) = result {
            owner.retain_output_selection_visibility(snapshot.branch_id(), &identity);
            lineage
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .require_settlement_verification(&identity, reason);
            if let Some(membership) = work_membership {
                drop(membership.mark_local_required(identity));
            }
        }
        match (superseded, recorded.displaced) {
            (Some(superseded), displaced) => superseded.retire(displaced, owner),
            (None, Some(displaced)) => drop(owner.retire_released([displaced])),
            (None, None) => {}
        }
    }
}

/// Successful World effect is already authoritative here. Failure to retain
/// derived evidence records its typed full-verification requirement, and a
/// stop records that the registration is incomplete; neither can turn that
/// performed effect into a no-effect refusal. A commit whose facts
/// could not be rebased retains none, so no settlement is registered for it.
fn register_completed(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    owner: &SourceInvalidationOwner,
    application: &WorthQueryPrimaryGraphCommittedApplication,
    computation_source: super::super::ComputationSourceEvidence,
    computation: Option<super::ComputationRegistration>,
    consumed_outputs: &[crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence],
    runtime: &RelationalRuntime,
    snapshot: &SnapshotHandle,
    identity: Arc<RecordedSettlementIdentity>,
    work_membership: Option<Arc<crate::domain_computation::primary_graph::application_output_demand::RequiredWorkMembership>>,
    output_witness: Option<&super::super::SealedNativeOutputWitness>,
) -> Result<(), FullVerificationReason> {
    let rebased = &application.commit_evidence().observed_source_facts;
    let facts = rebased.retained().map_err(|failed| failed.reason)?;
    let facts = super::super::RetainedSourceFacts::retain(computation_source, facts)
        .with_payload_bytes(rebased.payload_bytes())
        .with_posting_continuation(rebased.posting_continuation());
    let read_basis = runtime
        .read_truth()
        .positioned_snapshot(snapshot)
        .map_err(|_| registration_reason(SettlementRegistrationStop::SourceUnavailable))?;
    let output_witness = output_witness.ok_or(FullVerificationReason::NativeRevisionUnavailable)?;
    let output_facts = owner
        .prepare_performed_output_facts(output_witness)
        .map_err(stopped)?
        .ok_or(FullVerificationReason::NativeRevisionUnavailable)?;
    let upstream = collect_consumed_output_upstream(consumed_outputs).map_err(stopped)?;
    // A publication may have evicted its full index. The consumed Native
    // evidence remains authoritative: compare it after the effect, then
    // establish its missing rows upstream-first before posting this consumer.
    crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence::establish_missing(execution, owner, consumed_outputs, runtime, snapshot, &read_basis)?;
    let stale_at_read_basis = own_effect_stale_ordinals(application).map_err(stopped)?;
    owner
        .register_completed_settlement(
            SettlementRegistration {
                computation,
                work_membership,
                identity,
                facts,
                output_facts: Some(output_facts),
                read_basis,
                stale_at_read_basis,
                requirement: None,
                upstream,
            },
            application
                .commit_evidence()
                .idempotency()
                .source_partition_identity(),
        )
        .map_err(registration_reason)
}

/// A republication re-creates a retained performed output at a later commit.
/// Nothing delivered between the performed read and that commit marked the
/// new row, so it registers as a retained delivery gap and its first reader
/// compares it in full. A requirement the predecessor's row already carries
/// continues unchanged, and a predecessor with no row to continue leaves the
/// republication without one.
#[allow(clippy::too_many_arguments)]
pub fn register_republished(
    owner: &SourceInvalidationOwner,
    predecessor: &RecordedSettlementIdentity,
    identity: Arc<RecordedSettlementIdentity>,
    facts: super::super::RetainedSourceFacts,
    consumed_outputs: &[crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence],
    output_witness: &super::super::SealedNativeOutputWitness,
    read_basis: worth_relational::facade::runtime::PositionedRelationalSnapshot,
) -> Result<(), FullVerificationReason> {
    use super::SourceSettlementCurrentness as Currentness;
    use worth_query_execution_contracts::facade::FullVerificationReason as Reason;
    let requirement = match owner
        .currentness(&read_basis, predecessor)
        .map_err(stopped)?
    {
        // No row here continues into the republication's. A foreign source
        // is a stop, so the registration is incomplete.
        Currentness::Foreign => return Err(Reason::RegistrationIncomplete),
        Currentness::FullVerificationRequired(reason) if reason.no_row_answers() => {
            return Err(reason)
        }
        Currentness::FullVerificationRequired(reason) => reason,
        Currentness::Clean | Currentness::Dirty(_) | Currentness::PendingUpstream(_) => {
            Reason::RetainedDeliveryGap
        }
    };
    let output_facts = owner
        .prepare_performed_output_facts(output_witness)
        .map_err(stopped)?
        .ok_or(Reason::NativeRevisionUnavailable)?;
    let upstream = collect_consumed_output_upstream(consumed_outputs).map_err(stopped)?;
    owner
        .register_completed_settlement(
            SettlementRegistration {
                computation: None,
                work_membership: None,
                identity,
                facts,
                output_facts: Some(output_facts),
                read_basis,
                stale_at_read_basis: im::OrdSet::new(),
                requirement: Some(requirement),
                upstream,
            },
            None,
        )
        .map_err(registration_reason)
}

/// Why the row of a commit that could not rebase its facts requires
/// verification.
impl From<RebaseVerificationFailure> for FullVerificationReason {
    fn from(reason: RebaseVerificationFailure) -> Self {
        reason.into_registration_requirement()
    }
}

fn registration_reason(stop: SettlementRegistrationStop) -> FullVerificationReason {
    match stop {
        SettlementRegistrationStop::Alignment(reason) => reason,
        SettlementRegistrationStop::Foreign
        | SettlementRegistrationStop::SourceUnavailable
        | SettlementRegistrationStop::Admission(_)
        | SettlementRegistrationStop::Edit(_) => FullVerificationReason::RegistrationIncomplete,
    }
}

/// An admission stop after the World effect cannot deny it. The row records
/// that its registration is incomplete, never the stop itself.
fn stopped(stop: CompanionPreflightStop) -> FullVerificationReason {
    registration_reason(SettlementRegistrationStop::Admission(stop))
}

/// The registration reads at the post-effect snapshot, so no later delivery
/// marks a source fact the effect itself moved. The row starts dirty there.
/// Its set is created empty here and never shared while it grows.
fn own_effect_stale_ordinals(
    application: &WorthQueryPrimaryGraphCommittedApplication,
) -> Result<im::OrdSet<usize>, worth_relational::facade::mvcc::CompanionPreflightStop> {
    let mut stale = im::OrdSet::new();
    for ordinal in application
        .commit_evidence()
        .source_facts_superseded_by_own_effect()
    {
        stale.insert(ordinal);
    }
    Ok(stale)
}

impl WorthQueryApplicationOutputLineage {
    pub fn require_settlement_verification(
        &mut self,
        identity: &RecordedSettlementIdentity,
        reason: FullVerificationReason,
    ) {
        let coordinate = identity.coordinate();
        if let Some(recorded) = self
            .by_source
            .get_mut(identity.source())
            .and_then(|branches| branches.get_mut(&coordinate.occurrence))
            .and_then(|history| history.get_mut(&coordinate.generation))
            .and_then(|records| records.get(identity.slot()))
            .and_then(|cell| cell.get())
        {
            recorded.require_verification(reason);
        }
    }
}

mod court_doors_for_test;
