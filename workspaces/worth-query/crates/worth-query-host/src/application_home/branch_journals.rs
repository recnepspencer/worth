//! Host-owned branch and fork ledgers using one Store Home's journal ports.
use std::sync::Arc;
use worth_execution::{report::Reportable, ExecutionRequest};
use worth_runtime_world::facade::PreparedWorldCheckpoint;
use worth_store_application::{
    ApplicationJournalCheckpoints, EncodedHomeFrame, QueryJournalStreamId as Stream,
};

use super::{runtime::DirectoryHome, HomeBranchCustody, HomeForkCatalog};

/// The registered application sections of a World-readmitted Directory Home.
#[doc(hidden)]
pub struct HomeBranchJournals {
    forks: Arc<HomeForkCatalog>,
    custody: Arc<HomeBranchCustody>,
}

impl HomeBranchJournals {
    pub fn attach(home: &DirectoryHome) -> Option<Arc<Self>> {
        let forks = Arc::new(HomeForkCatalog::directory(
            home.query_journal(Stream::Forks),
            home.home_identity(),
            home.query_journal_retention(),
        ));
        let custody = Arc::new(HomeBranchCustody::directory(
            home.query_journal(Stream::BranchCustody),
            home.home_identity(),
            Arc::clone(&forks),
        ));
        let journals = Arc::new(Self { forks, custody });
        home.install_application_journal_checkpoints(journals.clone())
            .then_some(journals)
    }

    pub fn forks(&self) -> Arc<HomeForkCatalog> {
        Arc::clone(&self.forks)
    }

    pub fn branch_custody(&self) -> Arc<HomeBranchCustody> {
        Arc::clone(&self.custody)
    }
}

impl ApplicationJournalCheckpoints for HomeBranchJournals {
    fn capture_forks(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<EncodedHomeFrame, Box<dyn Reportable + Send + Sync>> {
        self.forks
            .checkpoint(request)
            .map_err(|cause| Box::new(cause) as _)
    }

    fn capture_branch_custody(
        &self,
        world: &PreparedWorldCheckpoint,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<EncodedHomeFrame, Box<dyn Reportable + Send + Sync>> {
        self.custody
            .checkpoint(world, request)
            .map_err(|cause| Box::new(cause) as _)
    }
}
