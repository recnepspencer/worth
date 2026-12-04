//! Bridge writeback dispatch through the installed Query composition.
use crate::basis::{WorthQueryProductBranch, WorthQueryProductBranchAdmissionDenial};
use crate::domain_computation::primary_graph::conditional_operation::WorthQueryConditionalWritebackSource;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_bridge::facade::{
    BridgeCommittedWritebackOrigin, BridgeConditionalWritebackReceipt, BridgeWritebackEffectIntent,
    BridgeWritebackError, BridgeWritebackFeedbackContext, BridgeWritebackIdempotenceClass,
    PreparedBridgeConditionalWriteback, TruthBranchIdentity, TruthWritebackAuthority,
    TruthWritebackRequest,
};
use {
    crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn prepare_conditional_writeback(
        &self,
        source: &WorthQueryConditionalWritebackSource,
        intent: BridgeWritebackEffectIntent,
        idempotence: BridgeWritebackIdempotenceClass,
    ) -> Result<PreparedBridgeConditionalWriteback, BridgeWritebackError> {
        self.inner
            .runtime
            .bridge_ref()
            .ordinary()
            .prepare_conditional_writeback(source.bridge_source(), intent, idempotence)
    }

    #[doc(hidden)]
    pub fn execute_conditional_writeback(
        &self,
        prepared: &PreparedBridgeConditionalWriteback,
        feedback: Option<&BridgeWritebackFeedbackContext>,
        authority: &dyn TruthWritebackAuthority,
    ) -> Result<BridgeConditionalWritebackReceipt, BridgeWritebackError> {
        self.inner
            .runtime
            .bridge_ref()
            .ordinary()
            .commit_conditional_writeback(prepared, feedback, authority)
    }

    #[doc(hidden)]
    pub fn record_committed_writeback_origin(
        &self,
        commit: &worth_relational::facade::history::RelationalCommitReceipt,
        request: &TruthWritebackRequest,
    ) {
        let bridge = self.inner.runtime.bridge_ref().ordinary();
        if let Ok(position) = bridge.touch_position_of(commit.commit_id) {
            bridge.record_committed_writeback_origin(BridgeCommittedWritebackOrigin::from_commit(
                commit, position, request,
            ));
        }
    }

    #[doc(hidden)]
    pub fn admits_writeback_source(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        branch: WorthQueryProductBranch,
        request: &TruthWritebackRequest,
    ) -> Result<bool, WorthQueryProductBranchAdmissionDenial> {
        let selected = self.on_branch(branch).select(phase)?;
        let branch = selected.product().relational_basis().identity().branch_id();
        let Ok(execution) = execution_request_for(phase, self.inner.runtime.product_runtime_ref())
        else {
            return Ok(false);
        };
        Ok(self
            .inner
            .runtime
            .bridge_ref()
            .ordinary()
            .writeback_source_is_on_branch(
                request,
                &TruthBranchIdentity::relational(branch.clone()),
                &execution,
            ))
    }
}
