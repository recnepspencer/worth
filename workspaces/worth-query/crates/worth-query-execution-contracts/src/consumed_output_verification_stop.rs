use crate::authorization_denial_kind::WorthQueryOperationAuthorizationDenialKind;
use crate::managed_index_denial::WorthQueryManagedIndexWorkDenial;
use crate::verification_capacity_stop::VerificationCapacityStop;
use worth_relational::facade::mvcc::{CompanionCellEditStop, RelationalInterruptionEvent};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConsumedOutputVerificationStop {
    ManagedIndex(WorthQueryManagedIndexWorkDenial),
    Execution(worth_relational::facade::transactions::RelationalExecutionDenialCause),
    SourceQueryAuthorization(WorthQueryOperationAuthorizationDenialKind),
    Unavailable,
    CapacityExhausted(VerificationCapacityStop),
    PendingUpstream,
    RetryCurrentness(CompanionCellEditStop),
    WorkExhausted,
    /// The request was cancelled or ran out of time while verifying. The
    /// evidence was neither found current nor found missing.
    Interrupted(RelationalInterruptionEvent),
}

impl std::fmt::Display for ConsumedOutputVerificationStop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "native output verification: {self:?}")
    }
}
impl std::error::Error for ConsumedOutputVerificationStop {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ManagedIndex(cause) => Some(cause),
            Self::CapacityExhausted(cause) => Some(cause),
            Self::Execution(_)
            | Self::SourceQueryAuthorization(_)
            | Self::Unavailable
            | Self::PendingUpstream
            | Self::RetryCurrentness(_)
            | Self::WorkExhausted
            | Self::Interrupted(_) => None,
        }
    }
}
