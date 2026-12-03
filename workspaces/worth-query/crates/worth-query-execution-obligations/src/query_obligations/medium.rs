//! Query-defined opaque transport and actual publication observations.
use super::*;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::HomeIncarnation;

#[derive(Debug)]
pub enum QueryObligationPublicationOutcome {
    Pending,
    /// Staged to ride in the Home's next WAL member: nothing is durable yet.
    /// Observing the same frame again answers its real fate.
    Staged,
    Committed(worth_proof::DurablyCommitted<worth_proof::CommittedHomeQueryObligation>),
    ProvenNoEffect(worth_proof::NoEffectHomeQueryObligation),
    Refused(QueryObligationDenial),
    Unresolved,
}

/// Trusted Home adapter. Descriptive identity or an arbitrary implementation
/// does not authenticate physical Home custody or construct application service.
pub trait QueryObligationsMedium: std::fmt::Debug + Send + Sync {
    fn authority(&self) -> &worth_proof::HomeQueryObligationsAuthority;
    fn home(&self) -> HomeIdentity;
    fn incarnation(&self) -> HomeIncarnation;
    fn read_frame(
        &self,
        request: &ExecutionRequest<'_, '_>,
        position: u64,
    ) -> Result<Option<Vec<u8>>, QueryObligationDenial>;
    fn retain_output_blobs(
        &self,
        request: &ExecutionRequest<'_, '_>,
        payloads: Vec<Vec<u8>>,
    ) -> Result<Vec<QueryOutputBlob>, QueryObligationDenial>;
    fn read_output_blob(
        &self,
        request: &ExecutionRequest<'_, '_>,
        blob: QueryOutputBlob,
    ) -> Result<Vec<u8>, QueryObligationDenial>;
    fn reconcile_output_blobs(
        &self,
        request: &ExecutionRequest<'_, '_>,
        references: &QueryOutputBlobReferences,
    ) -> Result<(), QueryObligationDenial>;
    fn advance_publication(
        &self,
        request: &ExecutionRequest<'_, '_>,
        frame: &QueryObligationFrame,
    ) -> QueryObligationPublicationOutcome;
    fn acknowledge_no_effect(
        &self,
        proof: worth_proof::NoEffectHomeQueryObligation,
    ) -> Result<(), QueryObligationDenial>;
    /// Stage `frame` to ride in the Home's next WAL member, answering
    /// `Staged`, or answer exactly as `advance_publication` would.
    fn stage_publication(
        &self,
        request: &ExecutionRequest<'_, '_>,
        frame: &QueryObligationFrame,
    ) -> QueryObligationPublicationOutcome {
        self.advance_publication(request, frame)
    }
    /// Whether observing `frame` now answers without publishing the Home's
    /// staged entries. Only a frame still waiting in the stage answers `false`.
    fn staged_publication_settled(&self, _frame: &QueryObligationFrame) -> bool {
        true
    }
    /// Make every frame staged so far durable now.
    fn publish_staged(&self) {}
    /// Whether `frame`'s staged entry carries a real receipt proving it
    /// committed at its position. Never `true` for a frame still waiting,
    /// refused or of unknown fate.
    fn staged_publication_committed(&self, _frame: &QueryObligationFrame) -> bool {
        false
    }
}
