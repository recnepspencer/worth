//! Whole-product stream selection under the same disclosure as branch history.
use crate::{application_home::environment_fork::SessionBranches, program::InstallableProgram};
use worth_query_execution::facade::product::WorthQueryProductBranch;

use super::{
    decision::operate, BranchDenial, WorthQueryChangeCheckpoint, WorthQueryChangeStreamPage,
};

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Open a checkpoint at `branch`'s current head or read the exact bounded
    /// mainline since `after`. Advance with the returned checkpoint until
    /// the page is caught up. ReadBranches must be granted afresh. Use the
    /// newly serving branch after a fast-forward to follow the serving root.
    pub fn open_change_stream(
        &self,
        branch: WorthQueryProductBranch,
        after: Option<&WorthQueryChangeCheckpoint>,
    ) -> Result<WorthQueryChangeStreamPage, BranchDenial> {
        operate(self.session, |operation| {
            let disclosure = operation.admit_reading()?;
            operation.refuse_fork_branch(branch)?;
            let head = operation.observe(branch)?;
            operation
                .graph
                .open_mainline_change_stream(operation.execution, &disclosure, &head, after)
                .map_err(BranchDenial::ChangeStream)
        })
    }
}
