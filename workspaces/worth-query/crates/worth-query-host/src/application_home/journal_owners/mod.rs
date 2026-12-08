//! Query's mounted owners for the Store's opaque application journals.
mod query_corrections;
mod query_dispatch;
mod query_obligations;

use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_execution::facade::correction_material::{
    QueryCorrectionMaterialDenial, QueryCorrectionsMedium,
};
use worth_query_execution::facade::query_obligations::{
    QueryObligationDenial, QueryObligationsMedium,
};
use worth_store_application::QueryJournalStreamId as Stream;

use super::runtime::DirectoryHome;
use query_corrections::ApplicationQueryCorrections;
use query_dispatch::ApplicationHomeDispatchJournal;
pub use query_dispatch::{
    ApplicationHomeDispatchJournalDenial, ApplicationHomeDispatchJournalOperation,
    ApplicationHomeDispatchPublication,
};
use query_obligations::ApplicationQueryObligations;

/// Host custody for the journal endpoints of one World-readmitted Directory Home.
#[doc(hidden)]
pub struct HomeQueryJournalOwners {
    corrections: Arc<ApplicationQueryCorrections>,
    dispatch: Arc<ApplicationHomeDispatchJournal>,
    obligations: Arc<ApplicationQueryObligations>,
}

impl HomeQueryJournalOwners {
    /// Attach this Home's Query journal owners exactly once.
    pub fn attach(home: &DirectoryHome) -> Option<Self> {
        if !home.claim_query_journal_owners() {
            return None;
        }
        let identity = home.home_identity();
        let incarnation = home.incarnation();
        Some(Self {
            corrections: Arc::new(ApplicationQueryCorrections::new(
                home.query_journal(Stream::Corrections),
                identity,
                incarnation,
            )),
            dispatch: Arc::new(ApplicationHomeDispatchJournal::new(
                home.query_journal(Stream::Dispatch),
                identity,
                incarnation,
            )),
            obligations: Arc::new(ApplicationQueryObligations::new(
                home.query_journal(Stream::Obligations),
                home.blob_store_source(),
                identity,
                incarnation,
            )),
        })
    }

    pub fn query_corrections_medium(&self) -> Arc<dyn QueryCorrectionsMedium> {
        self.corrections.clone()
    }

    pub fn query_obligations_medium(&self) -> Arc<dyn QueryObligationsMedium> {
        self.obligations.clone()
    }

    pub fn query_dispatch_journal_operation(&self) -> ApplicationHomeDispatchJournalOperation {
        ApplicationHomeDispatchJournalOperation::issue(&self.dispatch)
    }

    pub fn admit_query_corrections(
        &self,
        proof: worth_proof::AdmittedHomeQueryCorrections,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryCorrectionMaterialDenial> {
        self.corrections.admit(proof, request)
    }

    pub(super) fn admit_query_obligations(
        &self,
        proof: worth_proof::AdmittedHomeQueryObligations,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        self.obligations.admit(proof, request)
    }

    pub(super) fn admit_query_dispatch(
        &self,
        proof: worth_proof::AdmittedHomeQueryDispatch,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), ApplicationHomeDispatchJournalDenial> {
        self.dispatch.admit(proof, request)
    }
}
