//! Named responsibilities for committing one prepared provider session.

pub mod evidence;
pub use worth_query_execution_lineage::facade::domain_computation::primary_graph::provider::session_commit::outbox_commit;
pub mod receipt_basis_retention;

pub use super::application_attempt_state::{
    WorthQueryMutationWorkCommitSeal, WorthQueryPreImageRetentionWork,
};
pub use super::application_attempt_state::{
    WorthQueryRetainedPreImageSeal, WorthQueryRetainedRelationPreImageSeal,
};
pub use evidence::WorthQueryCompletedCommitEvidenceStore;
pub use outbox_commit::WorthQueryCommittedDispatchOutboxBinding;
pub use outbox_commit::{
    WorthQueryCommittedDispatchOutboxBindingDenial, WorthQueryCommittedDispatchOutboxReceiptSeal,
    WorthQueryCommittedDispatchOutboxResolution,
};
pub use receipt_basis_retention::WorthQueryReceiptBasisRetentionStore;
pub use receipt_basis_retention::WorthQueryRetainedApplicationCommitBasis;

use super::WorthQueryPrimaryGraphProvider;
use crate::domain_computation::{
    WorthQueryProviderSessionFailure, WorthQueryProviderSessionProtocolStage,
};

pub(super) fn commit_prepared_session(
    provider: &WorthQueryPrimaryGraphProvider,
    session: crate::domain_computation::WorthQueryProviderSessionView<'_>,
    allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
) -> Result<
    crate::domain_computation::WorthQueryProviderCommitCompletion,
    crate::domain_computation::WorthQueryProviderSessionCommitStop,
> {
    super::application_attempt_state::commit_prepared_application(
        provider,
        session,
        allocation_policy,
    )
}

impl WorthQueryPrimaryGraphProvider {
    /// Ends the exact prepared provider session after preparation and discard.
    pub fn dry_run_prepared_session(
        &self,
        session: crate::domain_computation::WorthQueryProviderSessionView<'_>,
        allocation: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<
        crate::domain_computation::WorthQueryProviderCommitCompletion,
        crate::domain_computation::WorthQueryProviderSessionCommitStop,
    > {
        super::application_attempt_state::dry_run_prepared_application(self, session, allocation)
    }
}

pub(super) fn provider_failure(
    stage: WorthQueryProviderSessionProtocolStage,
    detail: impl Into<String>,
) -> WorthQueryProviderSessionFailure {
    WorthQueryProviderSessionFailure::new(
        crate::domain_computation::WorthQueryProviderSessionDenialKind::ProviderRejected,
        stage,
        detail,
        crate::domain_computation::WorthQueryProviderSessionProtocolCounters::default(),
    )
}

pub(super) fn snapshot_admission_failure(
    stage: WorthQueryProviderSessionProtocolStage,
    denial: crate::domain_computation::primary_graph::WorthQueryExactBasisSnapshotDenial,
    detail: &'static str,
) -> WorthQueryProviderSessionFailure {
    let kind = match denial {
        crate::domain_computation::primary_graph::WorthQueryExactBasisSnapshotDenial::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots,
        } => crate::domain_computation::WorthQueryProviderSessionDenialKind::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots,
        },
        crate::domain_computation::primary_graph::WorthQueryExactBasisSnapshotDenial::RetentionCapacityExhausted => {
            crate::domain_computation::WorthQueryProviderSessionDenialKind::RetentionCapacityExhausted
        }
        crate::domain_computation::primary_graph::WorthQueryExactBasisSnapshotDenial::RetentionIdentityExhausted => {
            crate::domain_computation::WorthQueryProviderSessionDenialKind::RetentionIdentityExhausted
        }
        crate::domain_computation::primary_graph::WorthQueryExactBasisSnapshotDenial::SnapshotIdentityExhausted => {
            crate::domain_computation::WorthQueryProviderSessionDenialKind::SnapshotIdentityExhausted
        }
        _ => crate::domain_computation::WorthQueryProviderSessionDenialKind::ProviderRejected,
    };
    WorthQueryProviderSessionFailure::new(
        kind,
        stage,
        detail,
        crate::domain_computation::WorthQueryProviderSessionProtocolCounters::default(),
    )
}
