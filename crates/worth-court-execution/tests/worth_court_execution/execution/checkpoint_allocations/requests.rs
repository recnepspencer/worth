//! Serial and leased request backing for the checkpoint allocation courts.
use worth_execution::{
    CancellationSource, CancellationToken, ExecutionRequest, ExecutionResourceLease, LeaseRequest,
    SerialRequest,
};
use worth_foundational::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};

pub(super) enum Backing<'authority> {
    Serial(SerialRequest),
    Leased(ExecutionResourceLease<'authority>),
}

impl Backing<'_> {
    pub(super) fn request(&self) -> ExecutionRequest<'_, '_> {
        match self {
            Self::Serial(request) => ExecutionRequest::serial(request),
            Self::Leased(lease) => ExecutionRequest::leased(lease),
        }
    }
}

/// An accounted policy with these ceilings, or a worker-only one.
#[derive(Clone, Copy, Debug)]
pub(super) enum Policy {
    Native,
    Accounted { memory: u64, work: u64 },
}

pub(super) const ACCOUNTED: Policy = Policy::Accounted {
    memory: 1 << 16,
    work: 1 << 40,
};

fn policy(policy: Policy) -> ExecutionRequestPolicy {
    let (posture, determinism) = (
        ExecutionPosture::Serial,
        DeterminismContract::CanonicalBitwise,
    );
    match policy {
        Policy::Native => {
            ExecutionRequestPolicy::for_workers(posture, determinism, std::num::NonZeroUsize::MIN)
        }
        Policy::Accounted { memory, work } => ExecutionRequestPolicy::new(
            posture,
            determinism,
            ExecutionBudget::new(std::num::NonZeroUsize::MIN, Some(memory), Some(work)),
        ),
    }
}

pub(super) fn serial(shape: Policy) -> Backing<'static> {
    Backing::Serial(SerialRequest::from_policy(
        &policy(shape),
        CancellationSource::new().token(),
        None,
    ))
}

/// A lease of the process authority; its courts run in an isolated process.
pub(super) fn leased(shape: Policy) -> Backing<'static> {
    Backing::Leased(
        crate::work_ceiling::ordinary_context::authority()
            .request_lease(LeaseRequest {
                policy: policy(shape),
                deadline: None,
                cancellation: CancellationToken::new(),
            })
            .unwrap(),
    )
}
