//! Store's byte-oriented endpoints for the Home's registered application streams.
use super::WorldReadmittedApplicationHome;
use crate::{ApplicationQueryJournal, QueryJournalStreamId};
use std::sync::Arc;

impl WorldReadmittedApplicationHome<(), (), (), (), ()> {
    /// Attach the application-owned manifest sections before World can checkpoint.
    pub fn install_application_journal_checkpoints(
        &self,
        sections: Arc<dyn crate::ApplicationJournalCheckpoints>,
    ) -> bool {
        self.home
            .context
            .checkpoint
            .application_sections
            .set(sections)
            .is_ok()
    }

    /// Issue weak retention custody to a catalog whose handles may outlive Home close.
    pub fn query_journal_retention(&self) -> crate::HomeFrontierRetentionSource {
        self.home.context.frontier_retention().downgrade()
    }

    /// Access to the Store-backed output byte catalog of this Home.
    pub fn output_blob_store(&self) -> crate::HomeOutputBlobs {
        crate::HomeOutputBlobs::new(&self.home.context.serving)
    }

    /// Reserve the Query owner's single mount for this Home's journals.
    #[doc(hidden)]
    pub fn claim_query_journal_owners(&self) -> bool {
        self.home
            .context
            .query_journal_owners_claimed
            .set(())
            .is_ok()
    }

    /// Lend the one Store endpoint for this stream after World readmission.
    pub fn query_journal(&self, stream: QueryJournalStreamId) -> Arc<ApplicationQueryJournal> {
        use QueryJournalStreamId as Stream;

        let context = &self.home.context;
        Arc::clone(match stream {
            Stream::Obligations => &context.query_obligations,
            Stream::Corrections => &context.query_corrections,
            Stream::Dispatch => &context.query_dispatch,
            Stream::Forks => &context.forks,
            Stream::BranchCustody => &context.branch_custody,
        })
    }
}
