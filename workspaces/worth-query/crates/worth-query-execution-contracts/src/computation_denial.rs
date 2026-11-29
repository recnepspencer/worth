//! Why a managed computation, or one checkpoint of it, refused to go on.

/// A limit the computation met. Each variant is one cause: the computation's
/// own declarations, the request's execution policy, or the process
/// authority it leases from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryManagedComputationResourceDenial {
    ForeignAdmissionClock,
    /// The computation's declared work, or the policy's work ceiling, is
    /// spent.
    WorkExhausted,
    /// A work count did not fit its counter.
    WorkCounterOverflow,
    /// A deliberate billing call requires an explicitly accounted execution contract.
    AccountingUnavailable,
    /// What the computation retains would pass its declared bytes.
    RetainedBytesExhausted,
    /// Temporary kernel scratch passed its declared ceiling.
    ScratchCapacityExceeded,
    /// A result passed the bytes its pattern declared for one result.
    ResultCapacityExceeded,
    /// A declared byte count does not fit a byte count.
    CapacityOverflow,
    /// Native backing failed after its request cause was classified.
    NativeAllocationRefused {
        kind: worth_execution::ExecutionPhysicalAllocationDenialKind,
        requested_payload_bytes: Option<u64>,
    },
    /// The authority could not add a charged reservation to its byte counter.
    ChargedBytesOverflow,
    /// A memory limit refused a reservation. `level` names the limit, the
    /// innermost one that refused, and `admitted` is the room it left.
    MemoryLimit {
        requested: u64,
        admitted: u64,
        level: WorthQueryMemoryLimitLevel,
    },
    /// The policy asks for more workers than the authority admits.
    WorkerLimit,
    /// The policy asks for more memory than the authority admits.
    PolicyMemoryLimit,
    /// The policy's work ceiling passes the one it runs under.
    WorkLimit,
    /// A pattern ran under a lease that is not its run's.
    NestedLeaseMisuse,
    /// Query refused a second public advancement on the same thread.
    NestedAdvancementOpening,
    /// Query refused custody lent by a different installed runtime.
    ForeignAdvancementPhase,
    /// Bytes were reserved where no request's execution was running.
    NoActiveExecutionScope,
    /// The policy names an equivalence contract the authority does not hold.
    EquivalenceContractUnavailable,
}

/// Which limit refused a memory reservation. Limits are checked innermost
/// first, so a reservation over its request's policy is refused the same way
/// whatever other requests hold; only the process's refusal can clear when
/// they release.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryMemoryLimitLevel {
    /// The requested lease or the serial request reached its own policy limit.
    Policy,
    /// A policy above the request refused the reservation.
    PolicyAncestor(u32),
    /// The process's memory, which every request shares.
    Process,
    /// The bytes the pattern itself declared for what it holds.
    Declared,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryManagedComputationInterruption {
    Cancelled,
    DeadlineExceeded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryManagedComputationCheckpointDenial {
    Resource(WorthQueryManagedComputationResourceDenial),
    Interrupted(WorthQueryManagedComputationInterruption),
    /// A pattern the computation ran stopped; its run reports why.
    NestedPatternStopped,
}

#[derive(Debug, Eq, PartialEq)]
pub enum WorthQueryManagedComputationDenial<Stopped> {
    Owner(Stopped),
    Panicked,
    Resource(WorthQueryManagedComputationResourceDenial),
    Interrupted(WorthQueryManagedComputationInterruption),
    /// A pattern the computation ran stopped; its run reports why.
    NestedPatternStopped,
}

impl<Stopped> From<WorthQueryManagedComputationCheckpointDenial>
    for WorthQueryManagedComputationDenial<Stopped>
{
    fn from(denial: WorthQueryManagedComputationCheckpointDenial) -> Self {
        match denial {
            WorthQueryManagedComputationCheckpointDenial::Resource(denial) => {
                Self::Resource(denial)
            }
            WorthQueryManagedComputationCheckpointDenial::Interrupted(interruption) => {
                Self::Interrupted(interruption)
            }
            WorthQueryManagedComputationCheckpointDenial::NestedPatternStopped => {
                Self::NestedPatternStopped
            }
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryManagedComputationResourceDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::ForeignAdmissionClock => description!(
            "query.contracts.managed_computation_resource.foreign_admission_clock",
            Conflict,
            "Managed computation resource: foreign admission clock.",
        ),
        Self::WorkExhausted => description!(
            "query.contracts.managed_computation_resource.work_exhausted",
            Exhausted,
            "Managed computation resource: work exhausted.",
        ),
        Self::WorkCounterOverflow => description!(
            "query.contracts.managed_computation_resource.work_counter_overflow",
            Exhausted,
            "Managed computation resource: work counter overflow.",
        ),
        Self::AccountingUnavailable => description!(
            "query.contracts.managed_computation_resource.accounting_unavailable",
            Unavailable,
            "Managed computation resource: accounting unavailable.",
        ),
        Self::RetainedBytesExhausted => description!(
            "query.contracts.managed_computation_resource.retained_bytes_exhausted",
            Exhausted,
            "Managed computation resource: retained bytes exhausted.",
        ),
        Self::ScratchCapacityExceeded => description!(
            "query.contracts.managed_computation_resource.scratch_capacity_exceeded",
            Exhausted,
            "Managed computation resource: scratch capacity exceeded.",
        ),
        Self::ResultCapacityExceeded => description!(
            "query.contracts.managed_computation_resource.result_capacity_exceeded",
            Exhausted,
            "Managed computation resource: result capacity exceeded.",
        ),
        Self::CapacityOverflow => description!(
            "query.contracts.managed_computation_resource.capacity_overflow",
            Exhausted,
            "Managed computation resource: capacity overflow.",
        ),
        Self::NativeAllocationRefused { .. } => description!(
            "query.contracts.managed_computation_resource.native_allocation_refused",
            Exhausted,
            "Managed computation resource: native allocation refused.",
        ),
        Self::ChargedBytesOverflow => description!(
            "query.contracts.managed_computation_resource.charged_bytes_overflow",
            Exhausted,
            "Managed computation resource: charged bytes overflow.",
        ),
        Self::MemoryLimit { .. } => description!(
            "query.contracts.managed_computation_resource.memory_limit",
            Exhausted,
            "Managed computation resource: memory limit.",
        ),
        Self::WorkerLimit => description!(
            "query.contracts.managed_computation_resource.worker_limit",
            Exhausted,
            "Managed computation resource: worker limit.",
        ),
        Self::PolicyMemoryLimit => description!(
            "query.contracts.managed_computation_resource.policy_memory_limit",
            Exhausted,
            "Managed computation resource: policy memory limit.",
        ),
        Self::WorkLimit => description!(
            "query.contracts.managed_computation_resource.work_limit",
            Exhausted,
            "Managed computation resource: work limit.",
        ),
        Self::NestedLeaseMisuse => description!(
            "query.contracts.managed_computation_resource.nested_lease_misuse",
            InvalidInput,
            "Managed computation resource: nested lease misuse.",
        ),
        Self::NestedAdvancementOpening => description!(
            "query.contracts.managed_computation_resource.nested_advancement_opening",
            InvalidInput,
            "Managed computation resource: nested advancement opening.",
        ),
        Self::ForeignAdvancementPhase => description!(
            "query.contracts.managed_computation_resource.foreign_advancement_phase",
            Conflict,
            "Managed computation resource: foreign advancement phase.",
        ),
        Self::NoActiveExecutionScope => description!(
            "query.contracts.managed_computation_resource.no_active_execution_scope",
            InvalidInput,
            "Managed computation resource: no active execution scope.",
        ),
        Self::EquivalenceContractUnavailable => description!(
            "query.contracts.managed_computation_resource.equivalence_contract_unavailable",
            Unavailable,
            "Managed computation resource: equivalence contract unavailable.",
        ),
    }
});

impl std::error::Error for WorthQueryManagedComputationResourceDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

worth_query_admission::query_denial_report!(WorthQueryManagedComputationInterruption, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Cancelled => description!(
            "query.contracts.managed_computation_interruption.cancelled",
            Cancelled,
            "Managed computation interruption: cancelled.",
        ),
        Self::DeadlineExceeded => description!(
            "query.contracts.managed_computation_interruption.deadline_exceeded",
            DeadlineElapsed,
            "Managed computation interruption: deadline exceeded.",
        ),
    }
});

impl std::error::Error for WorthQueryManagedComputationInterruption {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

worth_query_admission::query_denial_report!(WorthQueryManagedComputationCheckpointDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Resource(cause) => description!(
            "query.contracts.managed_computation_checkpoint.resource",
            from cause,
            "Managed computation checkpoint: resource.",
        ),
        Self::Interrupted(cause) => description!(
            "query.contracts.managed_computation_checkpoint.interrupted",
            from cause,
            "Managed computation checkpoint: interrupted.",
        ),
        Self::NestedPatternStopped => description!(
            "query.contracts.managed_computation_checkpoint.nested_pattern_stopped",
            InvalidInput,
            "Managed computation checkpoint: nested pattern stopped.",
        ),
    }
});

impl std::error::Error for WorthQueryManagedComputationCheckpointDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Resource(cause) => Some(cause),
            Self::Interrupted(cause) => Some(cause),
            Self::NestedPatternStopped => None,
        }
    }
}

worth_query_admission::query_denial_report!(impl [Stopped: std::fmt::Debug + Send + Sync + 'static] WorthQueryManagedComputationDenial<Stopped>, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Owner(..) => description!(
            "query.contracts.managed_computation.owner",
            InvalidInput,
            "Managed computation: owner.",
        ),
        Self::Panicked => description!(
            "query.contracts.managed_computation.panicked",
            Defect,
            "Managed computation: panicked.",
        ),
        Self::Resource(cause) => description!(
            "query.contracts.managed_computation.resource",
            from cause,
            "Managed computation: resource.",
        ),
        Self::Interrupted(cause) => description!(
            "query.contracts.managed_computation.interrupted",
            from cause,
            "Managed computation: interrupted.",
        ),
        Self::NestedPatternStopped => description!(
            "query.contracts.managed_computation.nested_pattern_stopped",
            InvalidInput,
            "Managed computation: nested pattern stopped.",
        ),
    }
});

impl<Stopped: std::fmt::Debug + Send + Sync + 'static> std::error::Error
    for WorthQueryManagedComputationDenial<Stopped>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Resource(cause) => Some(cause),
            Self::Interrupted(cause) => Some(cause),
            Self::Owner(_) | Self::Panicked | Self::NestedPatternStopped => None,
        }
    }
}
