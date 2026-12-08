//! Prepare one append or apply one actual terminal fact to the member prefix.
use super::super::super::membership::SelectedRecord;
use super::*;
use crate::physical_runtime::anchored_publication::retention::{
    reclaim_before_write, CaptureWait, ReclamationFailure,
};
use crate::physical_runtime::durability::WalCommitRequirement;
use crate::physical_runtime::record_serving::{
    DurableRecordAppendFailure, PreparedDurableRecordAppend,
};
use crate::physical_runtime::{PhysicalMutationOutcome, PhysicalRecordId};
use std::panic::{catch_unwind, AssertUnwindSafe};

pub(super) fn submit_next(
    shared: &Arc<PublicationShared>,
    records: &AnchoredRecords<'_>,
    port: Option<&dyn AnchoredRecordStepCustodyPort>,
    mut plan: PublicationPlan,
    interruption: Option<Arc<ExecutionInterruptionView>>,
) -> Result<(), OpFailure> {
    let (index, staging) = {
        let state = shared.state();
        let staging = state.progress.staging_open.is_some()
            || shared.identity.name == super::super::super::staging::ledger_name();
        (state.progress.written_batches, staging)
    };
    if staging {
        reclaim_before_write(
            records.runtime,
            plan.deadline,
            interruption.as_ref(),
            CaptureWait::StagedMember,
            |deadline| {
                super::super::release_basis::request(plan.name, plan.header.generation, deadline)
            },
        )
        .map_err(|failure| match failure {
            ReclamationFailure::Interrupted(stop) => OpFailure::OriginalRequestStopped(stop),
            ReclamationFailure::Unavailable(outcome) => {
                OpFailure::RetentionCheckpointUnavailable(outcome)
            }
        })?;
    }
    let (append, contents, kind, next_plan, final_selection) = if let Some((append, contents)) =
        plan.members
            .next_batch(index, plan.placement, plan.deadline)
    {
        (
            append,
            contents,
            AnchoredRecordStepKind::Members { batch_index: index },
            Some(plan),
            None,
        )
    } else {
        let prefix = shared.state().progress.prefix.clone();
        let (append, selection) = super::anchor_step::prepare(&mut plan, shared.identity, &prefix)?;
        (
            append,
            Vec::new(),
            AnchoredRecordStepKind::Anchor,
            None,
            Some(selection),
        )
    };
    let retired = {
        let mut state = shared.state();
        state.progress.final_selection = final_selection;
        state.progress.kind = kind;
        state.progress.contents = contents;
        if state.stopped {
            next_plan
        } else {
            state.plan = next_plan;
            None
        }
    };
    drop(retired);
    let prepared = append
        .prepare_with_interruption(&records.runtime.record_submission(), interruption)
        .map_err(|failure| append_failure(&shared.state().progress, failure))?;
    let identity = prepared_identity(&prepared);
    let companion = {
        let state = shared.state();
        state
            .progress
            .final_selection
            .as_ref()
            .filter(|_| kind == AnchoredRecordStepKind::Anchor)
            .and_then(|selection| selection.ledger.as_ref())
            .map(|_| super::super::super::staging::ledger_name().anchor())
    };
    let step = AcceptedStep::new(
        shared.identity,
        kind,
        identity,
        index,
        companion,
        shared.owner.clone(),
        Arc::downgrade(shared),
    );
    // The exact accepted identity is retained before foreign registration, spawn or delivery.
    let stopped = {
        let mut state = shared.state();
        let stopped = state.stopped;
        state.progress.accepted = Some(step.clone());
        stopped
    };
    let refusal = if stopped {
        Some(OpFailure::Stopped)
    } else {
        port.and_then(|port| retain(&step, port).err())
    };
    if let Some(cause) = refusal {
        match cancel_unstarted(records.runtime, prepared) {
            UnstartedCancellation::Terminal(fact) => step.finish(&fact, None),
            UnstartedCancellation::Refused { prepared, cause } => {
                step.refuse_unstarted(prepared, cause);
                return Err(OpFailure::StepSettlement(
                    AnchoredRecordStepSettlementFailure::UnstartedCancellationRefused(cause),
                ));
            }
        }
        return Err(cause);
    }
    match prepared {
        PreparedDurableRecordAppend::Prepared(prepared) => {
            // A staged receipt survives loss of the serving root. A full
            // WAL barrier keeps both the ledger link and its earlier data.
            let durability = if staging && kind == AnchoredRecordStepKind::Anchor {
                WalCommitRequirement::FullSync
            } else {
                WalCommitRequirement::StoreDefault
            };
            prepared.start_anchored_step(step, durability);
        }
        PreparedDurableRecordAppend::Terminal(fact) => step.finish(&fact, None),
    }
    Ok(())
}

fn retain(
    step: &Arc<AcceptedStep>,
    port: &dyn AnchoredRecordStepCustodyPort,
) -> Result<(), OpFailure> {
    match catch_unwind(AssertUnwindSafe(|| step.retain(port))) {
        Ok(result) => result.map_err(OpFailure::StepCustody),
        Err(_) => Err(OpFailure::Panicked),
    }
}

pub(super) fn settle_accepted(
    shared: &PublicationShared,
    records: &AnchoredRecords<'_>,
) -> Result<Settlement, OpFailure> {
    let step = {
        let state = shared.state();
        match state.progress.accepted.clone() {
            Some(step) => step,
            None if state.preparing => return Ok(Settlement::Pending),
            None => return Ok(Settlement::Settled),
        }
    };
    let Some(terminal) = step.terminal() else {
        if let Some(cause) = step.unstarted_refusal_without_attempt() {
            return Err(OpFailure::StepSettlement(
                AnchoredRecordStepSettlementFailure::UnstartedCancellationRefused(cause),
            ));
        }
        return Ok(Settlement::Pending);
    };
    let mut state = shared.state();
    let progress = &mut state.progress;
    if !progress
        .accepted
        .as_ref()
        .is_some_and(|accepted| Arc::ptr_eq(accepted, &step))
    {
        // Another endpoint applied this terminal while it was being observed.
        return Ok(Settlement::Settled);
    }
    progress.last_terminal = Some(terminal.clone());
    let selected = match terminal.outcome() {
        PhysicalMutationOutcome::Completed(done) => done.persisted_records(),
        PhysicalMutationOutcome::ProvenNoEffect(fate) => {
            let cause = append_failure(
                progress,
                DurableRecordAppendFailure::ProvenNoEffect(fate.clone()),
            );
            return retire_with(state, cause);
        }
        PhysicalMutationOutcome::Indeterminate(fate) => {
            let cause = append_failure(
                progress,
                DurableRecordAppendFailure::Indeterminate(fate.clone()),
            );
            return retire_with(state, cause);
        }
    };
    match progress.kind {
        AnchoredRecordStepKind::Members { .. } => {
            if selected.len() != progress.contents.len() {
                let cause = append_failure(
                    progress,
                    DurableRecordAppendFailure::CompletedWithoutRecords,
                );
                return retire_with(state, cause);
            }
            let contents = std::mem::take(&mut progress.contents);
            progress.prefix.extend(selected.iter().zip(contents).map(
                |(record, (sha256, length))| {
                    AnchoredRecordMemberLocator::new(
                        PhysicalRecordId::from_persisted(*record),
                        sha256,
                        length,
                    )
                },
            ));
            progress.written_batches += 1;
            progress.accepted = None;
            if let Some(cause) = terminal.settlement_failure() {
                return retire_with(state, OpFailure::StepSettlement(cause));
            }
        }
        AnchoredRecordStepKind::Anchor => {
            let ledger = progress
                .final_selection
                .as_ref()
                .is_some_and(|plan| plan.ledger.is_some());
            if selected.len() != super::anchor_step::anchor_records(ledger) {
                return retire_with(
                    state,
                    AnchoredRecordPublicationFailure::CompletedWithoutRecord.into(),
                );
            }
            let Some(plan) = progress.final_selection.take() else {
                return retire_with(state, OpFailure::Stopped);
            };
            finish_anchor(shared, records, state, plan, selected);
            if let Some(cause) = terminal.settlement_failure() {
                return Err(OpFailure::StepSettlement(cause));
            }
        }
    }
    Ok(Settlement::Settled)
}

fn finish_anchor(
    shared: &PublicationShared,
    records: &AnchoredRecords<'_>,
    mut state: std::sync::MutexGuard<'_, State<RecordPublication>>,
    plan: FinalSelection,
    selected: &[worth_store_physical_format::PersistedRecordIdentity],
) {
    let membership = plan.membership.bind_selected(SelectedRecord {
        record: selected[0],
        record_sha256: plan.record_sha256,
        generation: shared.identity.generation,
    });
    let emptied_ledger = plan.ledger.map(|ledger| {
        ledger.membership.bind_selected(SelectedRecord {
            record: selected[1],
            record_sha256: ledger.record_sha256,
            generation: ledger.generation,
        })
    });
    // Save actual selection before cache insertion or guard release.
    state.progress.terminal = Some(AnchoredRecordPublished::Published(
        membership.described(plan.name),
    ));
    state.live = false;
    let retired = (
        state.interruption.take(),
        state.progress.accepted.take(),
        state.progress.staging_open.take(),
    );
    drop(state);
    drop(retired);
    records.remember(plan.name, membership);
    if let Some(ledger) = emptied_ledger {
        records.remember(super::super::super::staging::ledger_name(), ledger);
    }
}

fn append_failure(progress: &RecordProgress, failure: DurableRecordAppendFailure) -> OpFailure {
    match progress.kind {
        AnchoredRecordStepKind::Members { .. } => AnchoredRecordPublicationFailure::MemberWrite {
            written_batches: progress.written_batches,
            failure: super::super::member_writes::member_failure(failure),
        },
        AnchoredRecordStepKind::Anchor => super::super::door_failure(failure),
    }
    .into()
}

fn retire_with(
    state: std::sync::MutexGuard<'_, State<RecordPublication>>,
    cause: OpFailure,
) -> Result<Settlement, OpFailure> {
    retire(state);
    Err(cause)
}

/// Claim what is retired under the lock, then release it without that lock.
pub(super) fn retire(mut state: std::sync::MutexGuard<'_, State<RecordPublication>>) {
    state.stopped = true;
    state.live = false;
    let retired = (
        state.plan.take(),
        state.interruption.take(),
        state.progress.accepted.take(),
        state.progress.staging_open.take(),
    );
    drop(state);
    drop(retired);
}
