//! Native owner causes retained without fabricating a graph invariant verdict.
use super::{
    WorthQueryInvariantExecutionDenialKind as Kind,
    WorthQueryInvariantExecutionFailurePosture as Posture,
};
use worth_execution::{
    ExecutionAllocationDenial, ExecutionAllocationDenialClass as Class,
    ExecutionPhysicalAllocationDenialKind as Physical, LeaseDenial, MapKernelStop as Stop,
    WorkCeilingDenial as Request,
};
use worth_relational::facade::mvcc::{
    RelationalOperationInterruption, RelationalTransactionStagingDenial,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum NativeDenial {
    Execution(worth_relational::facade::transactions::CommitExecutionDenial),
    Validation(std::sync::Arc<worth_relational::facade::mvcc::TransactionCommitError>),
    PublicationReadmission(std::sync::Arc<worth_relational::facade::mvcc::TransactionCommitError>),
    PublicationCellRegistration(
        worth_relational::facade::mvcc::PublicationCompanionRegistrationStop,
    ),
    HeadCellBranchIdentity(worth_query_execution_contracts::facade::WorthQueryHeadCellBranchIdentityRefusal),
    PublicationCompanion(worth_relational::facade::mvcc::CompanionPreflightStop),
    Staging(RelationalTransactionStagingDenial),
    Content(worth_relational::facade::content::RelationalContentDenial),
    AuthoredRetirement(Box<worth_relational::facade::publication::PublicationError>),
    Allocation(ExecutionAllocationDenial),
    ManagedSource(worth_relational::facade::runtime::ManagedIndexSourcePreparationDenial),
}
impl NativeDenial {
    pub(super) fn allocation(&self) -> Option<&ExecutionAllocationDenial> {
        match self {
            Self::AuthoredRetirement(_)
            | Self::PublicationCompanion(_)
            | Self::PublicationReadmission(_)
            | Self::PublicationCellRegistration(_)
            | Self::HeadCellBranchIdentity(_) => None,
            Self::Staging(denial) => denial.allocation_denial(),
            Self::Allocation(denial) => Some(denial),
            Self::Validation(error) => match error.as_ref() {
                worth_relational::facade::transactions::TransactionCommitError::Conflict {
                    error,
                    ..
                } => error.allocation_denial(),
                _ => None,
            },
            Self::Execution(_) | Self::ManagedSource(_) | Self::Content(_) => None,
        }
    }
    pub(super) fn classification(&self) -> (Kind, Posture) {
        let Some(cause) = self.allocation() else {
            return (Kind::ProviderRejected, Posture::Denied);
        };
        match cause.classify() {
            Class::Request(Request::Stopped(Stop::Cancelled)) => (
                Kind::RequestInterrupted(RelationalOperationInterruption::Cancelled),
                Posture::Denied,
            ),
            Class::Request(Request::Stopped(Stop::DeadlineElapsed)) => (
                Kind::RequestInterrupted(RelationalOperationInterruption::TimedOut),
                Posture::Denied,
            ),
            Class::Request(Request::Admission(LeaseDenial::MemoryExhausted(
                worth_execution::MemoryLimitDenial::Capacity { .. },
            )))
            | Class::Physical(Physical::Allocator) => (Kind::AllocationDenied, Posture::Exhausted),
            Class::Request(Request::Admission(_))
            | Class::Request(Request::Stopped(
                Stop::WorkCounterOverflow
                | Stop::AccountingUnavailable
                | Stop::WorkCeiling
                | Stop::NestedStopped,
            ))
            | Class::Request(Request::Panicked)
            | Class::Physical(_) => (Kind::AllocationDenied, Posture::Denied),
        }
    }
}

impl std::fmt::Display for NativeDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Execution(_) => "Relational execution refused the invariant check.",
            Self::Validation(_) => "Relational rejected commit validation.",
            Self::PublicationReadmission(_) => "Relational refused publication readmission.",
            Self::PublicationCellRegistration(_) => {
                "Relational refused publication cell registration."
            }
            Self::HeadCellBranchIdentity(_) => "Relational refused head-cell branch identity lookup.",
            Self::PublicationCompanion(_) => "The Relational publication companion stopped.",
            Self::Staging(_) => "Relational refused to stage the transaction.",
            Self::Content(_) => "Relational rejected transaction content.",
            Self::AuthoredRetirement(_) => "Relational refused authored retirement.",
            Self::Allocation(_) => "Execution refused to allocate invariant working storage.",
            Self::ManagedSource(_) => "Relational refused managed source preparation.",
        })
    }
}

impl std::error::Error for NativeDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Content(cause) => Some(cause),
            Self::HeadCellBranchIdentity(cause) => Some(cause),
            Self::Allocation(cause) => Some(cause),
            Self::Execution(denial) => {
                let worth_relational::facade::transactions::CommitExecutionDenialKind::Cause(cause) =
                    &denial.kind;
                Some(cause)
            }
            Self::Validation(error) | Self::PublicationReadmission(error) => {
                match error.as_ref() {
                    worth_relational::facade::transactions::TransactionCommitError::Execution {
                        denial,
                        ..
                    } => {
                        let worth_relational::facade::transactions::CommitExecutionDenialKind::Cause(cause) = &denial.kind;
                        Some(cause)
                    }
                    _ => None,
                }
            }
            Self::PublicationCellRegistration(_)
            | Self::PublicationCompanion(_)
            | Self::Staging(_)
            | Self::AuthoredRetirement(_)
            | Self::ManagedSource(_) => None,
        }
    }
}
