//! Home custody that remains owned through Query preflight and World admission.
use super::*;
use std::sync::{Mutex, OnceLock};
use worth_query_execution::facade::application_installation::WorthQueryProgramApplicationRuntime;

pub(super) struct ServingHomeState<Schema, Program> {
    attachment: super::super::runtime::HomeAttachment<Schema, Program>,
    directory_path: OnceLock<std::path::PathBuf>,
    checkpoint_limits: ApplicationHomeCheckpointLimits,
    open_disposition: WorthQueryHomeOpenDisposition,
    #[cfg(feature = "remote-sessions")]
    scope_access_sequence: Mutex<crate::shared_access::ScopeAccessSequence>,
    root_change: Mutex<()>,
    owned: Arc<super::super::owned_holds::OwnedRuntimeHolds>,
    commit_watch: Arc<crate::background::commit_watch::CommitWatchRegistry>,
    transaction_taps: Arc<crate::application_home::diagnostics::TransactionTapRegistry>,
    environments: Arc<crate::application_home::environment_fork::EnvironmentForks>,
    durable_historical_bases: OnceLock<DurableHistoricalBasisStore>,
    memory_historical_bases: OnceLock<MemoryHistoricalBasisStore>,
    retained_branch_custody: Mutex<super::super::historical_cursor::RetainedBranchCustody>,
}

impl<Schema, Program> ServingHomeState<Schema, Program> {
    pub(super) fn take(
        home: HomeInner<Schema, Program>,
    ) -> (
        WorthQueryProgramApplicationRuntime<Schema, Program>,
        Option<ErasedDirectoryHome>,
        InstalledHomeAuthorizations<Schema>,
        Self,
    ) {
        let HomeInner {
            attachment,
            query,
            directory,
            directory_path,
            checkpoint_limits,
            open_disposition,
            #[cfg(feature = "remote-sessions")]
            scope_access_sequence,
            root_change,
            owned,
            commit_watch,
            transaction_taps,
            environments,
            durable_historical_bases,
            memory_historical_bases,
            retained_branch_custody,
            branch_authorization,
            fork_authorization,
        } = home;
        (
            query,
            directory,
            (branch_authorization, fork_authorization),
            Self {
                attachment,
                directory_path,
                checkpoint_limits,
                open_disposition,
                #[cfg(feature = "remote-sessions")]
                scope_access_sequence,
                root_change,
                owned,
                commit_watch,
                transaction_taps,
                environments,
                durable_historical_bases,
                memory_historical_bases,
                retained_branch_custody,
            },
        )
    }

    pub(super) fn resume(
        self,
        query: WorthQueryProgramApplicationRuntime<Schema, Program>,
        directory: Option<ErasedDirectoryHome>,
        (branch_authorization, fork_authorization): InstalledHomeAuthorizations<Schema>,
    ) -> WorthQueryApplicationHome<Schema, Program> {
        let Self {
            attachment,
            directory_path,
            checkpoint_limits,
            open_disposition,
            #[cfg(feature = "remote-sessions")]
            scope_access_sequence,
            root_change,
            owned,
            commit_watch,
            transaction_taps,
            environments,
            durable_historical_bases,
            memory_historical_bases,
            retained_branch_custody,
        } = self;
        WorthQueryApplicationHome::from_inner(HomeInner {
            attachment,
            query,
            directory,
            directory_path,
            checkpoint_limits,
            open_disposition,
            #[cfg(feature = "remote-sessions")]
            scope_access_sequence,
            root_change,
            owned,
            commit_watch,
            transaction_taps,
            environments,
            durable_historical_bases,
            memory_historical_bases,
            retained_branch_custody,
            branch_authorization,
            fork_authorization,
        })
    }

    pub(super) fn release_holds(&mut self) {
        self.owned.release_all();
        self.retained_branch_custody = Mutex::default();
        self.durable_historical_bases.take();
        self.memory_historical_bases.take();
    }
}
