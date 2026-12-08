//! Concrete obligation admission over the original Home journal transport.
use std::sync::{Arc, OnceLock};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{HomeIdentity, HomeIncarnation};
use worth_proof::{AdmittedHomeQueryObligations, HomeQueryObligationsOwner};
use worth_query_execution::facade::query_obligations::*;
use worth_store_application::{
    ApplicationQueryJournal, QueryJournalDenial, QueryJournalPublicationOutcome as Physical,
};
use worth_store_application::{HomeOutputBlobs, OutputBlobDenial, StoreOutputBlob};

pub(crate) struct ApplicationQueryObligations {
    blobs: HomeOutputBlobs,
    pub(crate) journal: Arc<ApplicationQueryJournal>,
    home: HomeIdentity,
    incarnation: HomeIncarnation,
    owner: HomeQueryObligationsOwner,
    authority: worth_proof::HomeQueryObligationsAuthority,
    admitted: OnceLock<AdmittedHomeQueryObligations>,
}
impl std::fmt::Debug for ApplicationQueryObligations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApplicationQueryObligations")
            .field("home", &self.home)
            .field("incarnation", &self.incarnation)
            .finish_non_exhaustive()
    }
}
impl ApplicationQueryObligations {
    pub(crate) fn new(
        journal: Arc<ApplicationQueryJournal>,
        blobs: HomeOutputBlobs,
        home: HomeIdentity,
        incarnation: HomeIncarnation,
    ) -> Self {
        let owner = HomeQueryObligationsOwner::fresh(home.bytes(), incarnation.fence());
        Self {
            blobs,
            journal,
            home,
            incarnation,
            authority: owner.authority(),
            owner,
            admitted: OnceLock::new(),
        }
    }
    pub(crate) fn admit(
        &self,
        proof: AdmittedHomeQueryObligations,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        self.owner.admit(&proof).map_err(incarnation)?;
        self.journal
            .readmit_prefix(proof.position(), proof.payload_digest(), request)
            .map_err(denial)?;
        self.admitted
            .set(proof)
            .map_err(|_| QueryObligationDenial::SupportUnavailable)
    }
}
impl QueryObligationsMedium for ApplicationQueryObligations {
    fn authority(&self) -> &worth_proof::HomeQueryObligationsAuthority {
        &self.authority
    }
    fn home(&self) -> HomeIdentity {
        self.home
    }
    fn incarnation(&self) -> HomeIncarnation {
        self.incarnation
    }
    fn read_frame(
        &self,
        request: &ExecutionRequest<'_, '_>,
        position: u64,
    ) -> Result<Option<Vec<u8>>, QueryObligationDenial> {
        self.journal
            .read_frame(request, position, QUERY_OBLIGATION_FRAME_MAX_BYTES)
            .map_err(denial)
    }
    fn retain_output_blobs(
        &self,
        request: &ExecutionRequest<'_, '_>,
        payloads: Vec<Vec<u8>>,
    ) -> Result<Vec<QueryOutputBlob>, QueryObligationDenial> {
        self.blobs
            .retain(request, payloads)
            .map(|blobs| {
                blobs
                    .into_iter()
                    .map(|blob| QueryOutputBlob {
                        sha256: blob.sha256,
                        bytes: blob.bytes,
                    })
                    .collect()
            })
            .map_err(blob_denial)
    }
    fn read_output_blob(
        &self,
        request: &ExecutionRequest<'_, '_>,
        blob: QueryOutputBlob,
    ) -> Result<Vec<u8>, QueryObligationDenial> {
        self.blobs
            .read(request, store_blob(&blob))
            .map_err(blob_denial)
    }
    fn reconcile_output_blobs(
        &self,
        request: &ExecutionRequest<'_, '_>,
        references: &QueryOutputBlobReferences,
    ) -> Result<(), QueryObligationDenial> {
        self.journal
            .admit_prefix(references.position(), references.payload_digest(), request)
            .map_err(denial)?;
        self.blobs
            .reconcile(
                request,
                &references.retained().iter().map(store_blob).collect(),
            )
            .map_err(blob_denial)
    }
    fn advance_publication(
        &self,
        request: &ExecutionRequest<'_, '_>,
        frame: &QueryObligationFrame,
    ) -> QueryObligationPublicationOutcome {
        if frame.home() != self.home {
            return QueryObligationPublicationOutcome::Refused(QueryObligationDenial::ForeignHome);
        }
        match self
            .journal
            .advance(request, frame.position(), frame.bytes())
        {
            Physical::Pending => QueryObligationPublicationOutcome::Pending,
            Physical::Committed { position, digest } => {
                QueryObligationPublicationOutcome::Committed(
                    self.owner
                        .acknowledge_query_obligation_commit(position, digest),
                )
            }
            Physical::ProvenNoEffect { position, digest } => {
                QueryObligationPublicationOutcome::ProvenNoEffect(
                    self.owner
                        .acknowledge_query_obligation_no_effect(position, digest),
                )
            }
            Physical::Refused(cause) => QueryObligationPublicationOutcome::Refused(denial(cause)),
            Physical::Unresolved => QueryObligationPublicationOutcome::Unresolved,
        }
    }
    fn stage_publication(
        &self,
        request: &ExecutionRequest<'_, '_>,
        frame: &QueryObligationFrame,
    ) -> QueryObligationPublicationOutcome {
        if frame.home() == self.home && self.journal.stage(request, frame.position(), frame.bytes())
        {
            return QueryObligationPublicationOutcome::Staged;
        }
        self.advance_publication(request, frame)
    }
    fn staged_publication_settled(&self, frame: &QueryObligationFrame) -> bool {
        self.journal.staged_settled(frame.position(), frame.bytes())
    }
    fn publish_staged(&self) {
        self.journal.publish_staged();
    }
    fn staged_publication_committed(&self, frame: &QueryObligationFrame) -> bool {
        frame.home() == self.home
            && self
                .journal
                .staged_committed(frame.position(), frame.bytes())
    }
    fn acknowledge_no_effect(
        &self,
        proof: worth_proof::NoEffectHomeQueryObligation,
    ) -> Result<(), QueryObligationDenial> {
        proof
            .subject()
            .admit_to(&self.authority)
            .map_err(incarnation)?;
        self.journal
            .acknowledge_no_effect(proof.subject().position(), proof.subject().payload_digest())
            .map_err(denial)
    }
}
fn incarnation(cause: worth_proof::HomeIncarnationDenial) -> QueryObligationDenial {
    match cause {
        worth_proof::HomeIncarnationDenial::ForeignHome => QueryObligationDenial::ForeignHome,
        worth_proof::HomeIncarnationDenial::StaleIncarnation => {
            QueryObligationDenial::StaleIncarnation
        }
    }
}
fn denial(cause: QueryJournalDenial) -> QueryObligationDenial {
    match cause {
        QueryJournalDenial::FrameTooLarge { bytes, maximum } => {
            QueryObligationDenial::FrameTooLarge {
                bytes: usize::try_from(bytes).unwrap_or(usize::MAX),
                maximum,
            }
        }
        QueryJournalDenial::PrefixMismatch => QueryObligationDenial::PrefixMismatch,
        QueryJournalDenial::IdentityExhausted => QueryObligationDenial::IdentityExhausted,
        QueryJournalDenial::OwnerUnavailable => QueryObligationDenial::OwnerUnavailable,
        QueryJournalDenial::Unavailable | QueryJournalDenial::AdmissionRequired => {
            QueryObligationDenial::SupportUnavailable
        }
        QueryJournalDenial::PublicationPending => QueryObligationDenial::PublicationPending,
        QueryJournalDenial::PublicationUnresolved => QueryObligationDenial::PublicationUnresolved,
        QueryJournalDenial::Execution(cause) => QueryObligationDenial::Execution(cause),
        QueryJournalDenial::Storage(cause) => QueryObligationDenial::Storage(cause),
    }
}

fn store_blob(blob: &QueryOutputBlob) -> StoreOutputBlob {
    StoreOutputBlob {
        sha256: blob.sha256,
        bytes: blob.bytes,
    }
}

fn blob_denial(cause: OutputBlobDenial) -> QueryObligationDenial {
    match cause {
        OutputBlobDenial::OwnerUnavailable => QueryObligationDenial::OwnerUnavailable,
        OutputBlobDenial::EmptyPayload => QueryObligationDenial::ObligationSubjectMismatch,
        OutputBlobDenial::UnknownBlob => QueryObligationDenial::UnknownObligation,
        OutputBlobDenial::MalformedCatalog => QueryObligationDenial::MalformedFrame,
        OutputBlobDenial::Checksum => QueryObligationDenial::Checksum,
        OutputBlobDenial::PublicationPending => QueryObligationDenial::PublicationPending,
        OutputBlobDenial::Storage(cause) => QueryObligationDenial::Storage(cause),
        OutputBlobDenial::Execution(cause) => QueryObligationDenial::Execution(cause),
    }
}
