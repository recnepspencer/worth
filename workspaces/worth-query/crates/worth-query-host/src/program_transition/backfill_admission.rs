//! Original-request resource admission and installation refusal routing.
use std::sync::Mutex;
use worth_execution::{
    ExecutionMemoryReservation, ExecutionRequest, MapKernelContext, MapKernelStop,
    WorkCeilingDenial,
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryManagedComputationResourceDenial,
    primary_graph::{
        WorthQueryPrimaryGraphInstallationDenial, WorthQueryPrimaryGraphInstallationDenialKind,
        WorthQueryProviderSessionControlStopKind, WorthQueryProviderSessionDenialKind,
    },
};

pub(super) fn reserve_retained(
    request: ExecutionRequest<'_, '_>,
    context: &mut MapKernelContext<'_, '_>,
    retained_memory: &Mutex<Vec<ExecutionMemoryReservation>>,
    bytes: u64,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    if bytes == 0 {
        return Ok(());
    }
    if let Some(reservation) = request
        .reserve_retained_memory_in_stage(context, bytes)
        .map_err(work_ceiling_denial)?
    {
        retained_memory
            .lock()
            .map_err(|_| retained_bytes_overflow())?
            .push(reservation);
    }
    Ok(())
}

/// Replace peak construction admission with the native retained amount.
pub(super) fn retain_native_bytes(
    memory: Option<ExecutionMemoryReservation>,
    retained_memory: &Mutex<Vec<ExecutionMemoryReservation>>,
    native_bytes: usize,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    if let Some(mut memory) = memory {
        let retained = u64::try_from(native_bytes).map_err(|_| retained_bytes_overflow())?;
        if retained > memory.bytes() {
            return Err(retained_bytes_overflow());
        }
        memory.resize(retained).map_err(|denial| {
            work_ceiling_denial(WorkCeilingDenial::Admission(
                worth_execution::LeaseDenial::MemoryExhausted(denial),
            ))
        })?;
        retained_memory
            .lock()
            .map_err(|_| retained_bytes_overflow())?
            .push(memory);
    }
    Ok(())
}

pub(super) fn charge_work(
    context: &mut MapKernelContext<'_, '_>,
    units: u64,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    context
        .checkpoint(units)
        .map_err(|stop| work_ceiling_denial(WorkCeilingDenial::Stopped(stop)))
}

pub(super) fn work_ceiling_denial(
    cause: WorkCeilingDenial,
) -> WorthQueryPrimaryGraphInstallationDenial {
    let kind = match cause {
        WorkCeilingDenial::Stopped(MapKernelStop::Cancelled) => {
            WorthQueryPrimaryGraphInstallationDenialKind::ExecutionControlStopped {
                kind: WorthQueryProviderSessionControlStopKind::Cancelled,
            }
        }
        WorkCeilingDenial::Stopped(MapKernelStop::DeadlineElapsed) => {
            WorthQueryPrimaryGraphInstallationDenialKind::ExecutionControlStopped {
                kind: WorthQueryProviderSessionControlStopKind::TimedOut,
            }
        }
        WorkCeilingDenial::Stopped(_) => {
            WorthQueryPrimaryGraphInstallationDenialKind::ExecutionDenied {
                kind: WorthQueryProviderSessionDenialKind::ExecutionResource {
                    denial: WorthQueryManagedComputationResourceDenial::WorkExhausted,
                    partition_identity: None,
                    policy_ancestor: None,
                },
            }
        }
        WorkCeilingDenial::Admission(_) => {
            WorthQueryPrimaryGraphInstallationDenialKind::ExecutionDenied {
                kind: WorthQueryProviderSessionDenialKind::ExecutionResource {
                    denial: WorthQueryManagedComputationResourceDenial::RetainedBytesExhausted,
                    partition_identity: None,
                    policy_ancestor: None,
                },
            }
        }
        WorkCeilingDenial::Panicked => {
            WorthQueryPrimaryGraphInstallationDenialKind::InvalidSchemaMember
        }
    };
    WorthQueryPrimaryGraphInstallationDenial::new(
        kind,
        format!("transition backfill stopped by execution budget: {cause:?}"),
    )
}

pub(super) fn retained_bytes_overflow() -> WorthQueryPrimaryGraphInstallationDenial {
    WorthQueryPrimaryGraphInstallationDenial::new(
        WorthQueryPrimaryGraphInstallationDenialKind::ExecutionDenied {
            kind: WorthQueryProviderSessionDenialKind::ExecutionResource {
                denial: WorthQueryManagedComputationResourceDenial::RetainedBytesExhausted,
                partition_identity: None,
                policy_ancestor: None,
            },
        },
        "transition backfill retained-memory calculation overflowed",
    )
}

pub(super) fn schema_denial(detail: impl Into<String>) -> WorthQueryPrimaryGraphInstallationDenial {
    WorthQueryPrimaryGraphInstallationDenial::new(
        WorthQueryPrimaryGraphInstallationDenialKind::InvalidSchemaMember,
        detail,
    )
}
