//! Run the same projection reader without acquiring or releasing its owner's snapshot.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::{
    retained_decision_facts::{RetainedSourceFacts, StorageControl},
    snapshot_lease::WorthQueryApplicationSnapshotLease,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphIntegrationHandle;
use std::cell::Cell;

use super::super::super::value_decode::{ValueDecodeSession, ValueDecodeState};
use super::reader_execution::ProjectionExecution;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

pub struct CompletedProjectionRead<Output> {
    pub output: Output,
    pub work: WorthQueryInvariantProjectionWork,
    pub realized_scope: WorthQueryRealizedProjectionScope,
    pub applied_consumptions:
        Vec<crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence>,
    pub consumed_outputs: BTreeMap<
        Arc<super::super::super::output_lineage::RecordedSettlementIdentity>,
        super::super::ConsumedOutputEvidence,
    >,
    pub dependent_source_facts: RetainedSourceFacts,
}

pub enum NativeReadAccess<'a> {
    Acquire,
    /// Acquire, and record what the read depends on.
    AcquireRecorded(&'a super::super::read_basis::ReadFootprintRecorder),
    Borrowed(&'a worth_relational::facade::runtime::RelationalRuntime),
    Applied(
        &'a worth_relational::facade::runtime::RelationalPinnedRead,
        &'a worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
        /// The committed runtime the caller already holds on loan, if any.
        Option<&'a worth_relational::facade::runtime::RelationalRuntime>,
    ),
}

impl<Schema: ApplicationSchema> WorthQueryApplicationProjectionAuthority<Schema> {
    pub(crate) fn project_borrowed<Output>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        lease: &WorthQueryApplicationSnapshotLease,
        maximum_work: Option<usize>,
        projection: impl FnOnce(
            &mut WorthQueryApplicationInvariantProjectionReader<'_, Schema>,
        ) -> Output,
        retention_control: StorageControl<'_, '_>,
    ) -> Result<CompletedProjectionRead<Output>, WorthQueryInvariantProjectionDenial> {
        self.read_snapshot(
            execution,
            maximum_work.map_or_else(
                WorthQueryInvariantProjectionWorkBudget::unbounded,
                WorthQueryInvariantProjectionWorkBudget::bounded,
            ),
            lease.product().relational_basis(),
            lease.snapshot(),
            projection,
            retention_control,
        )
    }

    pub(crate) fn read_snapshot<Output>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        work_budget: WorthQueryInvariantProjectionWorkBudget,
        basis: &worth_relational::facade::branch::AdmittedRelationalBranchBasis,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
        projection: impl FnOnce(
            &mut WorthQueryApplicationInvariantProjectionReader<'_, Schema>,
        ) -> Output,
        retention_control: StorageControl<'_, '_>,
    ) -> Result<CompletedProjectionRead<Output>, WorthQueryInvariantProjectionDenial> {
        self.read_native(
            execution,
            work_budget,
            basis,
            snapshot,
            None,
            None,
            projection,
            retention_control,
        )
    }

    pub(crate) fn read_native<Output>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        work_budget: WorthQueryInvariantProjectionWorkBudget,
        basis: &worth_relational::facade::branch::AdmittedRelationalBranchBasis,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
        applied: Option<(
            &worth_relational::facade::runtime::RelationalPinnedRead,
            &worth_relational::facade::runtime::RelationalPinnedRead<
                worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
            >,
        )>,
        own_outputs: Option<
            &worth_relational::facade::runtime::RelationalPinnedRead<
                worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
            >,
        >,
        projection: impl FnOnce(
            &mut WorthQueryApplicationInvariantProjectionReader<'_, Schema>,
        ) -> Output,
        retention_control: StorageControl<'_, '_>,
    ) -> Result<CompletedProjectionRead<Output>, WorthQueryInvariantProjectionDenial> {
        let access = match applied {
            Some((before, candidate)) => {
                NativeReadAccess::Applied(before, own_outputs.unwrap_or(candidate), None)
            }
            None => NativeReadAccess::Acquire,
        };
        self.read_native_with_access(
            execution,
            work_budget,
            basis,
            snapshot,
            access,
            projection,
            retention_control,
        )
    }
    pub(crate) fn read_native_with_access<Output>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        work_budget: WorthQueryInvariantProjectionWorkBudget,
        basis: &worth_relational::facade::branch::AdmittedRelationalBranchBasis,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
        access: NativeReadAccess<'_>,
        projection: impl FnOnce(
            &mut WorthQueryApplicationInvariantProjectionReader<'_, Schema>,
        ) -> Output,
        retention_control: StorageControl<'_, '_>,
    ) -> Result<CompletedProjectionRead<Output>, WorthQueryInvariantProjectionDenial> {
        let projection = Cell::new(Some(projection));
        let output = Cell::new(None);
        let drop_projection = || drop(projection.take());
        let drop_output = || drop(output.take());
        let completed = self.read_native_erased(
            execution,
            work_budget,
            basis,
            snapshot,
            access,
            &mut |reader| {
                let project = projection.take().expect("projection reader is called once");
                output.set(Some(project(reader)));
                ProjectionSlotGuard(&drop_output)
            },
            ProjectionSlotGuard(&drop_projection),
            retention_control,
        )?;
        let CompletedProjectionRead {
            output: output_guard,
            work,
            realized_scope,
            applied_consumptions,
            consumed_outputs,
            dependent_source_facts,
        } = completed;
        // Take the value before the guard clears the slot.
        let output = output.take().expect("projection reader completed");
        drop(output_guard);
        Ok(CompletedProjectionRead {
            output,
            work,
            realized_scope,
            applied_consumptions,
            consumed_outputs,
            dependent_source_facts,
        })
    }

    fn read_native_erased<'output>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        work_budget: WorthQueryInvariantProjectionWorkBudget,
        basis: &worth_relational::facade::branch::AdmittedRelationalBranchBasis,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
        access: NativeReadAccess<'_>,
        projection: &mut dyn FnMut(
            &mut WorthQueryApplicationInvariantProjectionReader<'_, Schema>,
        ) -> ProjectionSlotGuard<'output>,
        projection_guard: ProjectionSlotGuard<'_>,
        retention_control: StorageControl<'_, '_>,
    ) -> Result<
        CompletedProjectionRead<ProjectionSlotGuard<'output>>,
        WorthQueryInvariantProjectionDenial,
    > {
        let decode = ValueDecodeState::new(self.value_bindings.clone());
        read_native_with_access_erased(
            &self.graph,
            execution,
            &decode,
            access,
            projection_guard,
            &mut |native, value_decode, decode_work| {
                self.execute_reader(
                    execution,
                    native,
                    value_decode,
                    basis,
                    snapshot,
                    work_budget,
                    &mut *projection,
                    retention_control,
                    decode_work,
                )
            },
        )
    }
}

// Keep caller-owned values on the stack while giving the concrete read path
// custody of their drop. A decode or handoff refusal drops the projection
// output at the same boundary as the successful reader's other owned facts.
struct ProjectionSlotGuard<'a>(&'a dyn Fn());

impl Drop for ProjectionSlotGuard<'_> {
    fn drop(&mut self) {
        (self.0)();
    }
}

fn read_native_with_access_erased<'output>(
    graph: &WorthQueryPrimaryGraphIntegrationHandle,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    decode: &ValueDecodeState,
    access: NativeReadAccess<'_>,
    projection_guard: ProjectionSlotGuard<'_>,
    read: &mut dyn FnMut(
        NativeProjectionRead<'_>,
        &ValueDecodeSession<'_>,
        &Cell<Option<WorthQueryInvariantProjectionWork>>,
    ) -> ProjectionExecution<ProjectionSlotGuard<'output>>,
) -> Result<
    CompletedProjectionRead<ProjectionSlotGuard<'output>>,
    WorthQueryInvariantProjectionDenial,
> {
    let decode_work = Cell::new(None);
    let work = &decode_work;
    let decoded = decode.run(execution, move |value_decode| {
        let _projection_guard = projection_guard;
        let mut run = |native: NativeProjectionRead<'_>| {
            catch_unwind(AssertUnwindSafe(|| read(native, value_decode, work)))
        };
        match access {
            NativeReadAccess::Acquire | NativeReadAccess::AcquireRecorded(_) => {
                let recorder = match access {
                    NativeReadAccess::AcquireRecorded(recorder) => Some(recorder),
                    _ => None,
                };
                graph.with_runtime(execution, |runtime| {
                    run(NativeProjectionRead::Committed(runtime, recorder))
                })
            }
            NativeReadAccess::Borrowed(native) => {
                run(NativeProjectionRead::Committed(native, None))
            }
            NativeReadAccess::Applied(before, candidate, basis_runtime) => {
                run(NativeProjectionRead::Applied {
                    before,
                    candidate,
                    basis_runtime,
                })
            }
        }
    });
    let projected = decoded.map_err(|cause| {
        WorthQueryInvariantProjectionDenial::value_decode_stopped(cause, decode_work.get())
    })?;
    // Unwind only after the native runtime loan ends. The owning entrance
    // releases its snapshot; the borrowed entrance never does.
    let projected = match projected {
        Ok(projected) => projected,
        Err(payload) => resume_unwind(payload),
    };
    finish_native_read(decode, execution, projected)
}

fn finish_native_read<'output>(
    decode: &ValueDecodeState,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    projected: ProjectionExecution<ProjectionSlotGuard<'output>>,
) -> Result<
    CompletedProjectionRead<ProjectionSlotGuard<'output>>,
    WorthQueryInvariantProjectionDenial,
> {
    let ProjectionExecution {
        output,
        work,
        realized_scope,
        consumed_outputs,
        applied_consumptions,
        source_facts,
        exceeded,
        overflowed,
        exhausted,
        stopped,
    } = projected;
    let denial = if let Some(cause) = stopped {
        Some(WorthQueryInvariantProjectionDenial::execution_request_stopped(cause, Some(work)))
    } else if overflowed {
        Some(WorthQueryInvariantProjectionDenial::execution_request_stopped(
            worth_relational::facade::transactions::RelationalExecutionDenialCause::WorkCounterOverflow,
            Some(work),
        ))
    } else if exceeded {
        Some(WorthQueryInvariantProjectionDenial::work_budget_exceeded(
            work,
        ))
    } else {
        exhausted.then(|| {
            WorthQueryInvariantProjectionDenial::from_kind(
                crate::domain_computation::primary_graph::invariant_projection::admission_denial::WorthQueryInvariantProjectionDenialKind::RetentionCapacityExhausted,
            )
        })
    };
    if let Some(denial) = denial {
        return Err(match source_facts {
            Ok(_) => denial,
            Err(retention) => denial.with_retention_denial(retention),
        });
    }
    let dependent_source_facts = source_facts.map_err(|denial| {
        WorthQueryInvariantProjectionDenial::source_retention_denied(denial, work)
    })?;
    decode.check(execution).map_err(|cause| {
        WorthQueryInvariantProjectionDenial::value_decode_handoff_stopped(cause, Some(work))
    })?;
    Ok(CompletedProjectionRead {
        output,
        work,
        realized_scope,
        consumed_outputs,
        applied_consumptions,
        dependent_source_facts,
    })
}
