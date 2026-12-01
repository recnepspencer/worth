//! What a pre-seal admission denial says about its own producer.
use std::{error::Error, fmt};

use super::PhysicalMutationPreSealAdmissionDetail as Detail;
use crate::physical_runtime::{
    PhysicalDurabilityGroupAdmissionDenial as Group, PhysicalWalGroupAppendFailureCause as Wal,
};

impl fmt::Display for Detail {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::RecordPlanning(_) => "the record batch could not be planned on the current root",
            Self::WalAdmission(_) => "the write-ahead log did not admit the commit group",
            Self::GroupAdmission(_) => "the commit group did not admit the mutation",
            Self::PublicationReclaimFenced => "a storage reclaim fences publication",
        })
    }
}
impl Error for Detail {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::RecordPlanning(cause) => Some(cause),
            Self::WalAdmission(cause) => Some(cause),
            Self::GroupAdmission(cause) => Some(cause),
            Self::PublicationReclaimFenced => None,
        }
    }
}

impl fmt::Display for Wal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::RuntimeReleased => "the physical runtime was released",
            Self::SignalClockUnavailable => "the signal clock is unavailable",
            Self::OriginalRequestCancelled => "the publishing request was cancelled",
            Self::OriginalRequestDeadlineElapsed => "the publishing request's deadline elapsed",
            Self::Reservation(_) => "the log range could not be reserved",
            Self::PublicationGrowth => "retained storage has no room for the log range",
            Self::Append(_) => "the log append did not start",
        })
    }
}
impl Error for Wal {}

impl fmt::Display for Group {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::WidthExceeded {
                admitted,
                requested,
            } => {
                return write!(
                    formatter,
                    "the group holds {requested} members; the limit is {admitted}"
                )
            }
            Self::AggregateBytesExceeded {
                admitted,
                requested,
            } => {
                return write!(
                    formatter,
                    "the group holds {requested} bytes; the limit is {admitted} bytes"
                )
            }
            Self::QueueAgeExceeded { admitted, observed } => {
                return write!(
                    formatter,
                    "the mutation waited {observed} clock ticks; the limit is {admitted}"
                )
            }
            Self::AuthorityReleased => "the grouping authority was released",
            Self::GroupIdentityExhausted => "group identities are exhausted",
            Self::QueueClockRegressed => "the signal clock regressed",
            Self::DuplicateMutationIdentity => "the group holds one mutation twice",
            Self::DuplicateMemberIdentity => "the group holds one member twice",
            Self::DuplicateIdempotencyIdentity => "the group holds one idempotency key twice",
            Self::DuplicateUnresolvedMutation => "the mutation is already unresolved",
            Self::ForeignStore => "the mutation belongs to another Store",
            Self::ForeignRuntime => "the mutation belongs to another runtime",
            Self::DurabilityPolicyMismatch => "the mutation uses another durability policy",
            Self::SignalProfileMismatch => "the mutation uses another signal profile",
            Self::DurabilityBasisMismatch => "the mutation uses another durability basis",
            Self::IdempotencyAuthorityReleased => "the idempotency authority was released",
            Self::IdempotencyBindingMismatch => "the idempotency key names another mutation",
            Self::IdempotencyAlreadyGroupSealed => "the idempotency key's group already sealed",
            Self::IdempotencyProvenNoEffect => "the idempotency key already settled without effect",
            Self::IdempotencyReopenedUnresolved => {
                "the idempotency key was recovered with an unresolved fate"
            }
        };
        formatter.write_str(text)
    }
}
impl Error for Group {}
