//! Installing a cross-branch projection on an opened Home.
use super::runtime::WorthQueryApplicationHome;
use std::sync::Arc;
use worth_query_declaration::facade::cross_branch_projection::WorthCrossBranchProjectionSpec;
use worth_query_execution::facade::application_home_integration::install_cross_branch_projection;
use worth_query_execution::facade::application_invariants::{
    CrossBranchJournalCheck, WorthQueryCrossBranchInstallDenial, WorthQueryCrossBranchProjection,
};

/// Why a projection could not be installed on this Home. Nothing was installed.
#[derive(Debug)]
pub enum WorthQueryCrossBranchHomeDenial {
    /// The Home's journaled reachability could not be read back.
    JournalUnavailable,
    Install(WorthQueryCrossBranchInstallDenial),
}

worth_query_admission::query_denial_report!(
    WorthQueryCrossBranchHomeDenial, "query.host.cross_branch_install",
    "The cross-branch projection could not be installed on this Home.",
    match {
        Self::JournalUnavailable => (Unavailable),
        Self::Install(WorthQueryCrossBranchInstallDenial::WorldAlreadyAdmitting) => (Conflict),
        Self::Install(WorthQueryCrossBranchInstallDenial::Rebuild(_)) => (Conflict),
        Self::Install(_) => (Indeterminate),
    }
);

impl<Schema, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Rebuilds `projection` from every branch head and makes it the
    /// admission of every later head move. Install it right after opening,
    /// before the Home serves requests; a second install is refused. The
    /// rebuild is authoritative; the result counts heads whose journaled
    /// branch count it superseded because a head moved while no projection
    /// was installed.
    pub fn install_cross_branch_projection<P>(
        &self,
        projection: &Arc<WorthQueryCrossBranchProjection<P>>,
    ) -> Result<CrossBranchJournalCheck, WorthQueryCrossBranchHomeDenial>
    where
        P: WorthCrossBranchProjectionSpec + Send + Sync + 'static,
    {
        let journaled = match self.inner.directory.as_ref() {
            Some(directory) => directory
                .global_reachability_entries()
                .map_err(|_| WorthQueryCrossBranchHomeDenial::JournalUnavailable)?,
            None => Vec::new(),
        };
        let journaled = journaled
            .iter()
            .filter_map(|entry| worth_runtime_world::facade::reachability_entry(entry).transpose())
            .map(|entry| entry.map(<[u8]>::to_vec))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| WorthQueryCrossBranchHomeDenial::JournalUnavailable)?;
        let host = worth_execution::SerialRequest::from_memory(
            worth_execution::SerialMemoryBudget::new(None),
            worth_execution::CancellationToken::new(),
            None,
        );
        install_cross_branch_projection(
            self.graph_runtime(),
            self.inner.global.as_ref(),
            projection,
            journaled,
            &worth_execution::ExecutionRequest::serial(&host),
        )
        .map_err(WorthQueryCrossBranchHomeDenial::Install)
    }
}
