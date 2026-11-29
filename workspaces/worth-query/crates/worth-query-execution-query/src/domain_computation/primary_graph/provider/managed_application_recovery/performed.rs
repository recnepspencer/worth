//! Performed native recovery retains its original result and cleanup custody.
use super::*;
use crate::domain_computation::application_aftermath::WorthQueryAdmittedIdempotencyRead;
use crate::domain_computation::WorthQueryProviderSessionFailure;

/// A performed World successor has been handed to the normal Query pending
/// publication owner before this result is returned. A failed reply or pending
/// projection remains visible in the admitted idempotency read's posture.
pub struct WorthQueryManagedApplicationRecoveryPerformed {
    pub(super) inner: Box<ManagedApplicationRecoveryPerformedBody>,
}

pub(super) struct ManagedApplicationRecoveryPerformedBody {
    pub(crate) read:
        Result<WorthQueryAdmittedIdempotencyRead, WorthQueryApplicationIdempotencyResolutionDenial>,
    pub(crate) publication_failure: Option<WorthQueryProviderSessionFailure>,
    pub(crate) prior_cleanup_failure: Option<WorthQueryProductUnpublishedRecoveryReleaseFailure>,
    pub(crate) pending_cleanup: Option<WorthQueryProductUnpublishedRecovery>,
    pub(crate) original_owner: worth_runtime_world::facade::RuntimeWorldOwnerIdentity,
    pub(crate) original_world_commit: u64,
    pub(crate) original_native_commit: u64,
    pub(crate) original_native_version: u64,
    pub(crate) original_key: [u8; 32],
    pub(crate) original_outcome:
        crate::domain_computation::primary_graph::WorthQueryApplicationCommitOutcomeIdentity,
    pub(crate) conditional_definition_identity: Option<[u8; 32]>,
}

impl WorthQueryManagedApplicationRecoveryPerformed {
    #[inline(never)]
    pub(super) fn from_body(body: ManagedApplicationRecoveryPerformedBody) -> Self {
        Self {
            inner: Box::new(body),
        }
    }

    /// Match actual retained recovery custody to original owner data. No live
    /// receipt or publication witness is constructed by this comparison.
    pub fn matches_original_receipt(
        &self,
        _: &worth_query_execution_contracts::facade::WorthQueryProgramPublicationAccess,
        receipt: &super::super::WorthQueryRecoveredApplicationCommitReceipt,
    ) -> bool {
        use worth_foundational::facade::RecordedProductBranchReference;
        let same_world = match receipt.new_product_head() {
            RecordedProductBranchReference::Home(head) => {
                self.inner.original_owner.durable() == Some(head.branch().owner())
                    && head.selected_commit().ordinal() == self.inner.original_world_commit
            }
            RecordedProductBranchReference::Memory(head) => {
                self.inner.original_owner.durable().is_none()
                    && head.owner() == self.inner.original_owner.get()
                    && head.selected_commit() == self.inner.original_world_commit
            }
        };
        same_world
            && receipt.idempotency_key_identity() == &self.inner.original_key
            && receipt.outcome_identity() == self.inner.original_outcome
            && receipt.commit_reference().commit_id.0 == self.inner.original_native_commit
            && receipt.commit_reference().version_id.as_u64() == self.inner.original_native_version
    }

    /// Carries the performed handler's definition into a fresh-authorized read.
    /// Every other fresh component, and any explicit definition, stays intact.
    pub fn bind_performed_definition(
        &self,
        _: &worth_query_execution_contracts::facade::WorthQueryProgramPublicationAccess,
        fresh: WorthQueryApplicationIdempotencyBinding,
    ) -> WorthQueryApplicationIdempotencyBinding {
        self.bind_original_definition(fresh)
    }

    pub(crate) fn bind_original_definition(
        &self,
        fresh: WorthQueryApplicationIdempotencyBinding,
    ) -> WorthQueryApplicationIdempotencyBinding {
        if fresh.conditional_definition_identity().is_none() {
            fresh.bind_conditional_definition(self.inner.conditional_definition_identity.as_ref())
        } else {
            fresh
        }
    }

    /// Transfers the actual old record's cleanup custody without claiming refusal or completion.
    pub fn take_pending_cleanup(
        &mut self,
        _: &worth_query_execution_contracts::facade::WorthQueryProgramPublicationAccess,
    ) -> Option<WorthQueryProductUnpublishedRecovery> {
        self.take_original_cleanup()
    }

    pub(crate) fn take_original_cleanup(&mut self) -> Option<WorthQueryProductUnpublishedRecovery> {
        self.inner.pending_cleanup.take()
    }

    pub fn take_prior_cleanup_failure(
        &mut self,
        _: &worth_query_execution_contracts::facade::WorthQueryProgramPublicationAccess,
    ) -> Option<WorthQueryProductUnpublishedRecoveryReleaseFailure> {
        self.take_original_cleanup_failure()
    }

    pub(crate) fn take_original_cleanup_failure(
        &mut self,
    ) -> Option<WorthQueryProductUnpublishedRecoveryReleaseFailure> {
        self.inner.prior_cleanup_failure.take()
    }

    pub fn into_parts(
        self,
    ) -> (
        Result<WorthQueryAdmittedIdempotencyRead, WorthQueryApplicationIdempotencyResolutionDenial>,
        Option<WorthQueryProviderSessionFailure>,
        Option<WorthQueryProductUnpublishedRecoveryReleaseFailure>,
        Option<WorthQueryProductUnpublishedRecovery>,
    ) {
        let ManagedApplicationRecoveryPerformedBody {
            read,
            publication_failure,
            prior_cleanup_failure,
            pending_cleanup,
            ..
        } = *self.inner;
        (read, publication_failure, prior_cleanup_failure, pending_cleanup)
    }
}
