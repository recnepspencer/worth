//! Home custody that remains owned through Query preflight and World admission.
use super::*;
use std::sync::{Mutex, OnceLock};
use worth_query_execution::facade::application_installation::WorthQueryProgramApplicationRuntime;

pub(super) struct ServingHomeState {
    checkpoint_limits: ApplicationHomeCheckpointLimits,
    open_disposition: WorthQueryHomeOpenDisposition,
    scope_access_sequence: Mutex<crate::shared_access::ScopeAccessSequence>,
    root_change: Mutex<()>,
    owned: Arc<super::super::owned_holds::OwnedRuntimeHolds>,
    commit_watch: Arc<crate::background::commit_watch::CommitWatchRegistry>,
    environments: Arc<crate::application_home::environment_fork::EnvironmentForks>,
    durable_historical_bases: OnceLock<DurableHistoricalBasisStore>,
    memory_historical_bases: OnceLock<MemoryHistoricalBasisStore>,
    retained_branch_custody: Mutex<super::super::historical_cursor::RetainedBranchCustody>,
}

impl ServingHomeState {
    pub(super) fn take<Schema, Program>(
        home: WorthQueryApplicationHome<Schema, Program>,
    ) -> (
        WorthQueryProgramApplicationRuntime<Schema, Program>,
        Option<ErasedDirectoryHome>,
        Self,
    ) {
        let WorthQueryApplicationHome {
            query,
            directory,
            checkpoint_limits,
            open_disposition,
            scope_access_sequence,
            root_change,
            owned,
            commit_watch,
            environments,
            durable_historical_bases,
            memory_historical_bases,
            retained_branch_custody,
        } = home;
        (
            query,
            directory,
            Self {
                checkpoint_limits,
                open_disposition,
                scope_access_sequence,
                root_change,
                owned,
                commit_watch,
                environments,
                durable_historical_bases,
                memory_historical_bases,
                retained_branch_custody,
            },
        )
    }

    pub(super) fn resume<Schema, Program>(
        self,
        query: WorthQueryProgramApplicationRuntime<Schema, Program>,
        directory: Option<ErasedDirectoryHome>,
    ) -> WorthQueryApplicationHome<Schema, Program> {
        let Self {
            checkpoint_limits,
            open_disposition,
            scope_access_sequence,
            root_change,
            owned,
            commit_watch,
            environments,
            durable_historical_bases,
            memory_historical_bases,
            retained_branch_custody,
        } = self;
        WorthQueryApplicationHome {
            query,
            directory,
            checkpoint_limits,
            open_disposition,
            scope_access_sequence,
            root_change,
            owned,
            commit_watch,
            environments,
            durable_historical_bases,
            memory_historical_bases,
            retained_branch_custody,
        }
    }

    pub(super) fn release_holds(&mut self) {
        self.owned.release_all();
        self.retained_branch_custody = Mutex::default();
        self.durable_historical_bases.take();
        self.memory_historical_bases.take();
    }
}
