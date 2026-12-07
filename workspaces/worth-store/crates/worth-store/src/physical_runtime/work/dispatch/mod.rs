//! Store-owned dispatch admission for ready physical work.
//!
//! A ready work item reaches the instance executor along one
//! [`PhysicalDispatchRoute`]: the executor lane its effect waits in, the
//! backend capability its media call relies on, and the pressure class its
//! counters record. Dispatch admission never refuses for contention or
//! pacing; the blocking executor is the sole I/O admission and concurrency
//! authority, and it waits fairly instead. Admission refuses only work whose
//! consumer stopped or whose route cannot carry its declared operation.
mod binding;
mod route;

pub use binding::{PhysicalDispatchCompletion, PhysicalDispatchPlan};
pub(in crate::physical_runtime) use route::PhysicalBackendRequirement;
pub use route::{PhysicalBackgroundFamily, PhysicalDispatchRoute};

use worth_store_physical_backend::BackendCapabilityClaimWitness;

use super::{
    PhysicalWorkOperationFamily, PhysicalWorkPreEffectDenial, ReadyPhysicalWork,
    ResourceAdmittedPhysicalWork,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalDispatchDenial {
    PreEffect(PhysicalWorkPreEffectDenial),
    RouteMismatch {
        operation: PhysicalWorkOperationFamily,
        route: PhysicalDispatchRoute,
    },
    /// A residency claim names another store, frame or security scope than
    /// the work it would admit.
    ResidencyWorkMismatch,
}

impl PhysicalDispatchDenial {
    /// The single-origin classification of this dispatch denial.
    pub const fn disposition(self) -> crate::physical_runtime::executor::RefusalDisposition {
        match self {
            Self::PreEffect(denial) => denial.disposition(),
            Self::RouteMismatch { .. } | Self::ResidencyWorkMismatch => {
                crate::physical_runtime::executor::RefusalDisposition::PolicyOrBudgetDenied
            }
        }
    }
}

/// Admits `ready` along `route`, relying on `backend` for its media call.
pub(in crate::physical_runtime) fn admit(
    ready: ReadyPhysicalWork,
    route: PhysicalDispatchRoute,
    backend: (PhysicalBackendRequirement, BackendCapabilityClaimWitness),
) -> Result<ResourceAdmittedPhysicalWork, PhysicalDispatchDenial> {
    ready
        .require_consumer_active()
        .map_err(PhysicalDispatchDenial::PreEffect)?;
    let intent = ready.intent();
    if !route.carries(intent) {
        return Err(PhysicalDispatchDenial::RouteMismatch {
            operation: intent.operation(),
            route,
        });
    }
    debug_assert_eq!(route.requirement(), backend.0);
    ready
        .mark_dispatch_pressure(route.pressure())
        .map_err(PhysicalDispatchDenial::PreEffect)?;
    let plan = PhysicalDispatchPlan::lower(ready.intent(), route, backend);
    Ok(ResourceAdmittedPhysicalWork::new(ready, plan))
}
