//! A caller performs one preparation or observes one accepted physical step.
use super::super::super::membership::SelectedRecord;
use super::*;
use crate::physical_runtime::record_serving::{
    DurableRecordAppendFailure, PreparedDurableRecordAppend,
};
use crate::physical_runtime::{PhysicalMutationOutcome, PhysicalRecordId};
use std::panic::{catch_unwind, AssertUnwindSafe};

type OpFailure = AnchoredRecordOperationFailure;

impl AnchoredRecordPublicationOperation {
    pub fn step(
        self,
        records: &AnchoredRecords<'_>,
        custody: &dyn AnchoredRecordStepCustodyPort,
    ) -> AnchoredRecordPublicationStep {
        self.drive(records, Some(custody))
    }

    pub(in crate::physical_runtime::anchored_records) fn drive(
        mut self,
        records: &AnchoredRecords<'_>,
        custody: Option<&dyn AnchoredRecordStepCustodyPort>,
    ) -> AnchoredRecordPublicationStep {
        let result = catch_unwind(AssertUnwindSafe(|| {
            self.shared.require_receiver(records)?;
            if self.shared.state().accepted.is_some() {
                if !settle_accepted(&self.shared, records)? {
                    if self.shared.state().stopped {
                        return Err(AnchoredRecordOperationFailure::Stopped);
                    }
                    return Ok(false);
                }
                return Ok(true);
            }
            if self.shared.state().stopped {
                return Err(AnchoredRecordOperationFailure::Stopped);
            }
            submit_next(&self.shared, records, custody)?;
            Ok(false)
        }));
        match result {
            Ok(Ok(ready)) => {
                let terminal = self.shared.state().terminal.clone();
                if let Some(receipt) = terminal {
                    if let Some(custody) = self.custody.take() {
                        let _receipt = custody.terminate(PublicationDisposition::Published);
                    }
                    AnchoredRecordPublicationStep::Completed(receipt)
                } else if ready {
                    AnchoredRecordPublicationStep::Ready(self)
                } else {
                    AnchoredRecordPublicationStep::Pending(self)
                }
            }
            result => {
                let cause = match result {
                    Ok(Err(cause)) => cause,
                    Err(_) => {
                        let staging_open = {
                            let mut state = self.shared.state();
                            state.accepted.is_none().then(|| retire_failed(&mut state))
                        };
                        drop(staging_open);
                        OpFailure::Panicked
                    }
                    Ok(Ok(_)) => unreachable!(),
                };
                AnchoredRecordPublicationStep::Failed(AnchoredRecordPublicationFailureCustody {
                    stopped: self.stop(),
                    cause,
                })
            }
        }
    }
}

fn submit_next(
    shared: &Arc<PublicationShared>,
    records: &AnchoredRecords<'_>,
    port: Option<&dyn AnchoredRecordStepCustodyPort>,
) -> Result<(), OpFailure> {
    let fail = |cause| retire_before_acceptance(shared, cause);
    let interruption = shared.state().interruption.clone();
    if let Some(stop) = interruption.as_ref().and_then(|v| v.check_live().err()) {
        return Err(fail(OpFailure::OriginalRequestStopped(stop)));
    }
    let (plan, index, staging) = {
        let mut state = shared.state();
        let staging = state.staging_open.is_some()
            || shared.identity.name == super::super::super::staging::ledger_name();
        (state.plan.take(), state.written_batches, staging)
    };
    let mut plan = plan.ok_or(OpFailure::Stopped).map_err(fail)?;
    if staging {
        super::retention::reclaim_before_write(records.runtime, &plan, interruption.as_ref())
            .map_err(fail)?;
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
        let prefix = shared.state().prefix.clone();
        let (append, selection) = super::anchor_step::prepare(&mut plan, shared.identity, &prefix)
            .map_err(|cause| fail(cause.into()))?;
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
        state.final_selection = final_selection;
        state.kind = kind;
        state.contents = contents;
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
        .map_err(|failure| fail(append_failure(shared, failure)))?;
    let identity = match &prepared {
        PreparedDurableRecordAppend::Prepared(prepared) => prepared.mutation_identity(),
        PreparedDurableRecordAppend::Terminal(fact) => match fact.outcome() {
            PhysicalMutationOutcome::Completed(done) => done.mutation_identity(),
            PhysicalMutationOutcome::ProvenNoEffect(fate) => fate.mutation_identity(),
            PhysicalMutationOutcome::Indeterminate(fate) => fate.mutation_identity(),
        },
    };
    let companion = {
        let state = shared.state();
        state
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
        state.accepted = Some(step.clone());
        stopped
    };
    if stopped {
        match prepared {
            PreparedDurableRecordAppend::Prepared(prepared) => {
                settle_unstarted(records, prepared, &step)?
            }
            PreparedDurableRecordAppend::Terminal(fact) => step.finish(&fact, None),
        }
        return Err(AnchoredRecordOperationFailure::Stopped);
    }
    if let Some(port) = port {
        let retained = catch_unwind(AssertUnwindSafe(|| step.retain(port)));
        let cause = match retained {
            Ok(Ok(())) => None,
            Ok(Err(cause)) => Some(AnchoredRecordOperationFailure::StepCustody(cause)),
            Err(_) => Some(AnchoredRecordOperationFailure::Panicked),
        };
        if let Some(cause) = cause {
            match prepared {
                PreparedDurableRecordAppend::Prepared(prepared) => {
                    settle_unstarted(records, prepared, &step)?
                }
                PreparedDurableRecordAppend::Terminal(fact) => step.finish(&fact, None),
            }
            return Err(cause);
        }
    }
    match prepared {
        PreparedDurableRecordAppend::Prepared(prepared) => {
            prepared.start_anchored_step(step);
        }
        PreparedDurableRecordAppend::Terminal(fact) => step.finish(&fact, None),
    }
    Ok(())
}

fn settle_unstarted(
    records: &AnchoredRecords<'_>,
    prepared: crate::physical_runtime::PreparedPhysicalMutation,
    step: &AcceptedStep,
) -> Result<(), AnchoredRecordOperationFailure> {
    match records
        .runtime
        .record_submission()
        .cancel_prepared_before_group_seal(prepared)
    {
        crate::physical_runtime::PhysicalPreSealCancellationOutcome::ProvenNoEffect(fate) => step
            .finish(
                &crate::physical_runtime::PhysicalMutationTerminalFact::from_outcome(
                    PhysicalMutationOutcome::ProvenNoEffect(fate),
                ),
                None,
            ),
        crate::physical_runtime::PhysicalPreSealCancellationOutcome::NotCancelled {
            prepared,
            cause,
        } => {
            step.refuse_unstarted(prepared, cause);
            return Err(AnchoredRecordOperationFailure::StepSettlement(
                AnchoredRecordStepSettlementFailure::UnstartedCancellationRefused(cause),
            ));
        }
    }
    Ok(())
}

pub(super) fn settle_accepted(
    shared: &PublicationShared,
    records: &AnchoredRecords<'_>,
) -> Result<bool, AnchoredRecordOperationFailure> {
    let step = shared.state().accepted.clone();
    let Some(step) = step else {
        return Ok(true);
    };
    let Some(terminal) = step.terminal() else {
        if let Some(cause) = step.unstarted_refusal_without_attempt() {
            return Err(AnchoredRecordOperationFailure::StepSettlement(
                AnchoredRecordStepSettlementFailure::UnstartedCancellationRefused(cause),
            ));
        }
        return Ok(false);
    };
    let mut state = shared.state();
    state.last_terminal = Some(terminal.clone());
    let completed = match terminal.outcome() {
        PhysicalMutationOutcome::Completed(done) => done,
        PhysicalMutationOutcome::ProvenNoEffect(fate) => {
            let failure = append_failure_locked(
                &state,
                crate::physical_runtime::record_serving::DurableRecordAppendFailure::ProvenNoEffect(
                    fate.clone(),
                ),
            );
            let staging_open = retire_failed(&mut state);
            drop(state);
            drop(staging_open);
            return Err(failure.into());
        }
        PhysicalMutationOutcome::Indeterminate(fate) => {
            let failure = append_failure_locked(
                &state,
                crate::physical_runtime::record_serving::DurableRecordAppendFailure::Indeterminate(
                    fate.clone(),
                ),
            );
            let staging_open = retire_failed(&mut state);
            drop(state);
            drop(staging_open);
            return Err(failure.into());
        }
    };
    match state.kind {
        AnchoredRecordStepKind::Members { .. } => {
            if completed.persisted_records().len() != state.contents.len() {
                let failure = append_failure_locked(
                    &state,
                    crate::physical_runtime::record_serving::DurableRecordAppendFailure::CompletedWithoutRecords,
                );
                let staging_open = retire_failed(&mut state);
                drop(state);
                drop(staging_open);
                return Err(failure.into());
            }
            let contents = std::mem::take(&mut state.contents);
            state
                .prefix
                .extend(completed.persisted_records().iter().zip(contents).map(
                    |(record, (sha256, length))| {
                        AnchoredRecordMemberLocator::new(
                            PhysicalRecordId::from_persisted(*record),
                            sha256,
                            length,
                        )
                    },
                ));
            state.written_batches += 1;
            state.accepted = None;
        }
        AnchoredRecordStepKind::Anchor => {
            let ledger = state
                .final_selection
                .as_ref()
                .is_some_and(|plan| plan.ledger.is_some());
            let selected = completed.persisted_records();
            if selected.len() != super::anchor_step::anchor_records(ledger) {
                let staging_open = retire_failed(&mut state);
                drop(state);
                drop(staging_open);
                return Err(AnchoredRecordPublicationFailure::CompletedWithoutRecord.into());
            }
            let Some(plan) = state.final_selection.take() else {
                let staging_open = retire_failed(&mut state);
                drop(state);
                drop(staging_open);
                return Err(AnchoredRecordOperationFailure::Stopped);
            };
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
            let receipt = AnchoredRecordPublished::Published(membership.described(plan.name));
            // Save the actual selected identity before cache insertion or any subsequent work.
            state.terminal = Some(receipt);
            state.live = false;
            state.interruption = None;
            state.accepted = None;
            let staging_open = state.staging_open.take();
            drop(state);
            drop(staging_open);
            records.remember(plan.name, membership);
            if let Some(ledger) = emptied_ledger {
                records.remember(super::super::super::staging::ledger_name(), ledger);
            }
            if let Some(cause) = terminal.settlement_failure() {
                return Err(AnchoredRecordOperationFailure::StepSettlement(cause));
            }
            return Ok(true);
        }
    }
    if let Some(cause) = terminal.settlement_failure() {
        let staging_open = retire_failed(&mut state);
        drop(state);
        drop(staging_open);
        return Err(AnchoredRecordOperationFailure::StepSettlement(cause));
    }
    Ok(true)
}
fn append_failure(shared: &PublicationShared, failure: DurableRecordAppendFailure) -> OpFailure {
    append_failure_locked(&shared.state(), failure).into()
}
fn append_failure_locked(
    state: &PublicationState,
    failure: DurableRecordAppendFailure,
) -> AnchoredRecordPublicationFailure {
    match state.kind {
        AnchoredRecordStepKind::Members { .. } => AnchoredRecordPublicationFailure::MemberWrite {
            written_batches: state.written_batches,
            failure: super::super::member_writes::member_failure(failure),
        },
        AnchoredRecordStepKind::Anchor => super::super::door_failure(failure),
    }
}

fn retire_before_acceptance(shared: &PublicationShared, failure: OpFailure) -> OpFailure {
    let staging_open = retire_failed(&mut shared.state());
    drop(staging_open);
    failure
}

fn retire_failed(
    state: &mut PublicationState,
) -> Option<super::super::super::staging::OpenStaging> {
    state.stopped = true;
    state.live = false;
    state.interruption = None;
    state.plan = None;
    state.accepted = None;
    state.staging_open.take()
}
