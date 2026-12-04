//! The public outcome layout and terminal custody for elevation transitions.
pub(super) use super::{
    WorthQueryApplicationCleanupRequired, WorthQueryApplicationCommitDeferred,
    WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitOutcome,
    WorthQueryApplicationNoEffect, WorthQueryApplicationStaleAttempt,
};
pub(super) use crate::domain_computation::{
    primary_graph::provider::WorthQueryRecoveredApplicationCommitReceipt,
    WorthQueryProductPreparationPending, WorthQueryProductPreparationRefused,
    WorthQueryProductStaleApplication, WorthQueryProductUnpublishedApplication,
};

macro_rules! governance_transition_outcome {
    ($(#[$docs:meta])* $outcome:ident,
        $landed:ident($successor:ty) = $commit:path,
        $convert:ident($binding:ty) $(=> $restore:ident : $predecessor:ty)?,
        recovered $recovered:tt $(using $predecessor_field:ident)?,
    ) => {
        $(#[$docs])*
        #[derive(Debug)]
        pub enum $outcome {
            /// Immutable original meaning with the supplied predecessor, if any.
            RecoveredCommitted $recovered,
            CleanupRequired(Box<super::governance_transition_outcome::WorthQueryApplicationCleanupRequired>),
            ProductStale(super::governance_transition_outcome::WorthQueryProductStaleApplication $(, $predecessor)?),
            ProductUnpublished(super::governance_transition_outcome::WorthQueryProductUnpublishedApplication),
            ProductPreparationPending(super::governance_transition_outcome::WorthQueryProductPreparationPending),
            ProductPreparationRefused(super::governance_transition_outcome::WorthQueryProductPreparationRefused),
            /// Nothing was written. The cause says why.
            NoEffect(super::governance_transition_outcome::WorthQueryApplicationNoEffect $(, $predecessor)?),
            $landed($successor),
            /// The basis was stale at compare. Re-read and retry.
            Stale(super::governance_transition_outcome::WorthQueryApplicationStaleAttempt $(, $predecessor)?),
            Cancelled $(($predecessor))?,
            TimedOut,
            /// Refused before publication.
            Denied(super::governance_transition_outcome::WorthQueryApplicationCommitDenial $(, $predecessor)?),
            /// A recovery read established the commit never landed.
            Aborted $(($predecessor))?,
            Deferred(super::governance_transition_outcome::WorthQueryApplicationCommitDeferred),
            /// Whether the commit landed is unresolved.
            Indeterminate,
        }

        pub(super) fn $convert(
            outcome: super::governance_transition_outcome::WorthQueryApplicationCommitOutcome,
            binding: $binding,
        ) -> $outcome {
            use super::governance_transition_outcome::WorthQueryApplicationCommitOutcome;
            match outcome {
                WorthQueryApplicationCommitOutcome::OutputAdopted(_) => {
                    $outcome::Denied(super::governance_transition_outcome::output_adoption_refused() $(, binding.$restore())?)
                }
                WorthQueryApplicationCommitOutcome::RecoveredCommitted(receipt) => {
                    super::governance_transition_outcome::governance_transition_outcome!(
                        @recovered $outcome, receipt, binding $(, $predecessor_field)? $(, $restore)?
                    )
                }
                WorthQueryApplicationCommitOutcome::Committed(commit) =>
                    $outcome::$landed($commit(binding, commit)),
                WorthQueryApplicationCommitOutcome::Stale(stale) =>
                    $outcome::Stale(stale $(, binding.$restore())?),
                WorthQueryApplicationCommitOutcome::ProductStale(stale) =>
                    $outcome::ProductStale(stale $(, binding.$restore())?),
                WorthQueryApplicationCommitOutcome::Cancelled =>
                    $outcome::Cancelled $((binding.$restore()))?,
                WorthQueryApplicationCommitOutcome::TimedOut => $outcome::TimedOut,
                WorthQueryApplicationCommitOutcome::Denied(denial) =>
                    $outcome::Denied(denial $(, binding.$restore())?),
                WorthQueryApplicationCommitOutcome::Aborted =>
                    $outcome::Aborted $((binding.$restore()))?,
                WorthQueryApplicationCommitOutcome::Deferred(deferred) => $outcome::Deferred(deferred),
                WorthQueryApplicationCommitOutcome::ProductUnpublished(owner) => $outcome::ProductUnpublished(owner),
                WorthQueryApplicationCommitOutcome::ProductPreparationPending(owner) => $outcome::ProductPreparationPending(owner),
                WorthQueryApplicationCommitOutcome::ProductPreparationRefused(owner) => $outcome::ProductPreparationRefused(owner),
                WorthQueryApplicationCommitOutcome::NoEffect(no_effect) =>
                    $outcome::NoEffect(no_effect $(, binding.$restore())?),
                WorthQueryApplicationCommitOutcome::CleanupRequired(cleanup) => $outcome::CleanupRequired(cleanup),
                WorthQueryApplicationCommitOutcome::Indeterminate(_) => $outcome::Indeterminate,
            }
        }
    };
    (@recovered $outcome:ident, $receipt:ident, $binding:ident) => {
        $outcome::RecoveredCommitted($receipt)
    };
    (@recovered $outcome:ident, $receipt:ident, $binding:ident, $field:ident, $restore:ident) => {
        $outcome::RecoveredCommitted { receipt: $receipt, $field: $binding.$restore() }
    };
}

pub(super) use governance_transition_outcome;

pub(super) fn output_adoption_refused() -> WorthQueryApplicationCommitDenial {
    WorthQueryApplicationCommitDenial::provider_rejected_with_detail(
        worth_query_execution_contracts::facade::WorthQueryApplicationCommitDenialStage::ProviderCommit,
        "producer output adoption cannot fulfill this authored transition",
    )
}
