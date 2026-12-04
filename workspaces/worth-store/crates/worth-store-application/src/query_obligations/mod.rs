//! Concrete obligation admission over the original Home journal transport.
use crate::query_journal::{
    ApplicationQueryJournal, QueryJournalDenial, QueryJournalPublicationOutcome as Physical,
};
use std::sync::{Arc, OnceLock, Weak};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{HomeIdentity, HomeIncarnation};
use worth_proof::{AdmittedHomeQueryObligations, HomeQueryObligationsOwner};
use worth_query_execution::facade::query_obligations::*;
use worth_store::physical_runtime::ServingPhysicalRuntime;

mod output_blobs;

pub(crate) struct ApplicationQueryObligations {
    serving: Weak<ServingPhysicalRuntime>,
    journal: ApplicationQueryJournal,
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
        serving: &Arc<ServingPhysicalRuntime>,
        home: HomeIdentity,
        incarnation: HomeIncarnation,
    ) -> Self {
        let owner = HomeQueryObligationsOwner::fresh(home.bytes(), incarnation.fence());
        Self {
            serving: Arc::downgrade(serving),
            journal: ApplicationQueryJournal::new(serving, "query.obligations"),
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
            .admit_prefix(proof.position(), proof.payload_digest(), request)
            .map_err(denial)?;
        self.admitted
            .set(proof)
            .map_err(|_| QueryObligationDenial::SupportUnavailable)
    }
    pub(crate) fn require_admitted(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        self.journal
            .require_admitted(self.admitted.get().is_some(), request)
            .map_err(denial)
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
        let serving = self
            .serving
            .upgrade()
            .ok_or(QueryObligationDenial::OwnerUnavailable)?;
        output_blobs::retain(&serving, request, payloads)
    }
    fn read_output_blob(
        &self,
        request: &ExecutionRequest<'_, '_>,
        blob: QueryOutputBlob,
    ) -> Result<Vec<u8>, QueryObligationDenial> {
        let serving = self
            .serving
            .upgrade()
            .ok_or(QueryObligationDenial::OwnerUnavailable)?;
        output_blobs::read(&serving, request, blob)
    }
    fn reconcile_output_blobs(
        &self,
        request: &ExecutionRequest<'_, '_>,
        references: &QueryOutputBlobReferences,
    ) -> Result<(), QueryObligationDenial> {
        let serving = self
            .serving
            .upgrade()
            .ok_or(QueryObligationDenial::OwnerUnavailable)?;
        self.journal
            .admit_prefix(references.position(), references.payload_digest(), request)
            .map_err(denial)?;
        output_blobs::reconcile(&serving, request, references.retained())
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
