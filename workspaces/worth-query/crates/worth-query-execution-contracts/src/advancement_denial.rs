use crate::computation_denial::{
    WorthQueryManagedComputationInterruption,
    WorthQueryManagedComputationResourceDenial as Resource, WorthQueryMemoryLimitLevel,
};

/// Why an advancement could not return its ordinary result.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum WorthQueryAdvancementDenial {
    Resource(Resource),
    Interrupted(WorthQueryManagedComputationInterruption),
    /// A public call tried to open an advancement from an active host call or
    /// a member compute.
    NestedOpening,
    NestedStopped,
    Panicked,
}

impl WorthQueryAdvancementDenial {
    pub const fn is_transient(self) -> bool {
        match self {
            Self::Resource(Resource::NativeAllocationRefused { kind, .. }) => matches!(
                kind,
                worth_execution::ExecutionPhysicalAllocationDenialKind::Allocator
            ),
            Self::Resource(Resource::MemoryLimit { level, .. }) => match level {
                WorthQueryMemoryLimitLevel::Process => true,
                WorthQueryMemoryLimitLevel::Policy
                | WorthQueryMemoryLimitLevel::PolicyAncestor(_)
                | WorthQueryMemoryLimitLevel::Declared => false,
            },
            Self::Resource(
                Resource::WorkExhausted
                | Resource::WorkCounterOverflow
                | Resource::AccountingUnavailable
                | Resource::RetainedBytesExhausted
                | Resource::ScratchCapacityExceeded
                | Resource::ResultCapacityExceeded
                | Resource::CapacityOverflow
                | Resource::ChargedBytesOverflow
                | Resource::WorkerLimit
                | Resource::PolicyMemoryLimit
                | Resource::WorkLimit
                | Resource::NestedLeaseMisuse
                | Resource::NestedAdvancementOpening
                | Resource::ForeignAdmissionClock
                | Resource::ForeignAdvancementPhase
                | Resource::NoActiveExecutionScope
                | Resource::EquivalenceContractUnavailable,
            )
            | Self::Interrupted(
                WorthQueryManagedComputationInterruption::Cancelled
                | WorthQueryManagedComputationInterruption::DeadlineExceeded,
            )
            | Self::NestedOpening
            | Self::NestedStopped
            | Self::Panicked => false,
        }
    }
}

impl WorthQueryAdvancementDenial {
    pub fn provider_denial_cause(
        self,
    ) -> Result<
        crate::provider_session_denial_kind::WorthQueryProviderSessionDenialKind,
        crate::provider_session_denial_kind::WorthQueryProviderSessionControlStopKind,
    > {
        use crate::provider_session_denial_kind::{
            WorthQueryProviderSessionControlStopKind as Control,
            WorthQueryProviderSessionDenialKind as Kind,
        };
        match self {
            Self::Resource(denial) => Ok(crate::execution_denial::provider_resource_kind(
                denial, None,
            )),
            Self::Interrupted(WorthQueryManagedComputationInterruption::Cancelled) => {
                Err(Control::Cancelled)
            }
            Self::Interrupted(WorthQueryManagedComputationInterruption::DeadlineExceeded) => {
                Err(Control::TimedOut)
            }
            Self::NestedOpening => Ok(Kind::ExecutionResource {
                denial: Resource::NestedAdvancementOpening,
                partition_identity: None,
                policy_ancestor: None,
            }),
            Self::NestedStopped => Ok(Kind::ExecutionNestedPatternStopped {
                partition_identity: None,
            }),
            Self::Panicked => Ok(Kind::ExecutionWorkerPanicked {
                partition_identity: None,
            }),
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryAdvancementDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::Resource(cause) => {
            use worth_execution::report::Reportable;
            worth_query_admission::integration::denial_report::DenialDescription::from_cause(
                cause.report_code(), cause.diagnostic_summary(), cause,
            )
        },
        Self::Interrupted(cause) => {
            use worth_execution::report::Reportable;
            worth_query_admission::integration::denial_report::DenialDescription::from_cause(
                cause.report_code(), cause.diagnostic_summary(), cause,
            )
        },
        Self::NestedOpening => description!(
            "query.runtime.advancement.nested_opening",
            InvalidInput,
            "Advancement: nested opening.",
        ),
        Self::NestedStopped => description!(
            "query.runtime.advancement.nested_stopped",
            InvalidInput,
            "Advancement: nested stopped.",
        ),
        Self::Panicked => description!("query.runtime.advancement.panicked", Defect, "Advancement: panicked."),
    }
});

impl std::error::Error for WorthQueryAdvancementDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Interrupted(cause) => Some(cause),
            Self::Resource(cause) => Some(cause),
            Self::NestedOpening | Self::NestedStopped | Self::Panicked => None,
        }
    }
}
