#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PerformedPublicationRecoveryDenial {
    OwnerUnavailable(crate::lifecycle::RuntimeWorldOwnerUnavailable),
    Catalog(crate::history::CompositeHistoryCatalogDenial),
    MissingCommit,
    NotPerformed,
    Claimed,
    Consumed,
    ProtectionMismatch,
}
impl From<crate::history::CompositeHistoryCatalogDenial> for PerformedPublicationRecoveryDenial {
    fn from(value: crate::history::CompositeHistoryCatalogDenial) -> Self {
        Self::Catalog(value)
    }
}

use worth_execution::report::Disposition::{CorrectInput, Escalate, Final, Retry};
use worth_execution::report::RetryHint::AfterBackoff;

crate::denial_report::world_denial_report!(PerformedPublicationRecoveryDenial, "performed_publication_recovery", {
    Self::OwnerUnavailable(cause) => (
        "owner_unavailable",
        "The performed World publication owner is unavailable for recovery.",
        (from cause)
    ),
    Self::Catalog(cause) => (
        "catalog",
        "The history catalog refused recovery of the performed World publication.",
        (from cause)
    ),
    Self::MissingCommit => (
        "missing_commit",
        "The performed World publication commit is missing.",
        (NotFound, Final)
    ),
    Self::NotPerformed => (
        "not_performed",
        "The selected World history record is not a performed publication.",
        (InvalidInput, CorrectInput)
    ),
    Self::Claimed => (
        "claimed",
        "The performed World publication is already claimed for recovery.",
        (Conflict, Retry(AfterBackoff))
    ),
    Self::Consumed => (
        "consumed",
        "The performed World publication has already been consumed.",
        (Conflict, Final)
    ),
    Self::ProtectionMismatch => (
        "protection_mismatch",
        "The protection proof does not match the performed World publication.",
        (Invariant, Escalate)
    ),
});
