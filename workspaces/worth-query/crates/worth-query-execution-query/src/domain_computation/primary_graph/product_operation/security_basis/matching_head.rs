//! Reuse one already issued Query basis only while its World head is current.

use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

use super::*;

pub struct SelectedPermissionSecurityStop;

/// A current-head seal whose exact selected field indexes were prepared for
/// the same Native basis. This is the graph-read authority, separate from the
/// earlier permission-only seal.
pub struct SelectedPreparedReadSecurityBasis<'basis> {
    basis: WorthQueryProductSecurityBasis<'basis>,
}

impl SelectedPreparedReadSecurityBasis<'_> {
    pub fn snapshot_handle(&self) -> &worth_relational::facade::snapshots::SnapshotHandle {
        self.basis.snapshot_handle()
    }
}

mod coordination;
