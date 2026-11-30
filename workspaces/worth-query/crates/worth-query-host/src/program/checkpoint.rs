//! Policy-funded manual checkpoints of a program-typed Directory Home.

use worth_execution::ExecutionRequest;
use worth_foundational::facade::ExecutionRequestPolicy;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryCancellationSource, WorthQueryRequestScope,
};

use super::{Home, InstallableProgram};
use crate::application_home::{
    WorthQueryApplicationHomeCheckpoint, WorthQueryApplicationHomeCheckpointDenial,
    WorthQueryApplicationHomeCheckpointInspection,
};
use crate::session::lease::open_policy_lease;

impl<P: InstallableProgram> Home<P> {
    /// Captures a Directory checkpoint under `policy`.
    pub fn checkpoint(
        &self,
        policy: ExecutionRequestPolicy,
    ) -> Result<WorthQueryApplicationHomeCheckpoint, WorthQueryApplicationHomeCheckpointDenial>
    {
        self.funded(policy, |request| self.home.checkpoint(request))
    }

    /// Inspects the selected Directory checkpoint under `policy`.
    pub fn inspect_checkpoint(
        &self,
        policy: ExecutionRequestPolicy,
    ) -> Result<
        WorthQueryApplicationHomeCheckpointInspection,
        WorthQueryApplicationHomeCheckpointDenial,
    > {
        self.funded(policy, |request| self.home.inspect_checkpoint(request))
    }

    /// Settles an interrupted Directory checkpoint under `policy`.
    pub fn recover_checkpoint(
        &self,
        policy: ExecutionRequestPolicy,
    ) -> Result<WorthQueryApplicationHomeCheckpoint, WorthQueryApplicationHomeCheckpointDenial>
    {
        self.funded(policy, |request| self.home.recover_checkpoint(request))
    }

    fn funded<Value>(
        &self,
        policy: ExecutionRequestPolicy,
        operation: impl FnOnce(
            &ExecutionRequest<'_, '_>,
        ) -> Result<Value, WorthQueryApplicationHomeCheckpointDenial>,
    ) -> Result<Value, WorthQueryApplicationHomeCheckpointDenial> {
        let graph = self.home.graph_runtime();
        let scope = WorthQueryRequestScope::new(
            None,
            WorthQueryCancellationSource::new().token(),
            graph.runtime_clock().admission_clock().clone(),
        );
        let lease = open_policy_lease(graph, policy, &scope)
            .map_err(WorthQueryApplicationHomeCheckpointDenial::Execution)?;
        operation(&ExecutionRequest::leased(&lease))
    }
}
