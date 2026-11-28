//! Bridge writeback dispatch through the installed Query composition.
use crate::basis::{WorthQueryProductBranch, WorthQueryProductBranchAdmissionDenial};
use crate::domain_computation::primary_graph::conditional_operation::WorthQueryConditionalWritebackSource;
use crate::domain_computation::primary_graph::{
    WorthQueryAdvancementPhase, WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_bridge::facade::{
    BridgeConditionalWritebackReceipt,
    BridgeWritebackEffectIntent, BridgeWritebackError, BridgeWritebackFeedbackContext,
    BridgeWritebackIdempotenceClass, PreparedBridgeConditionalWriteback, TruthBranchIdentity,
    TruthWritebackAuthority, TruthWritebackRequest,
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
    pub fn admits_writeback_source(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        branch: WorthQueryProductBranch,
        request: &TruthWritebackRequest,
    ) -> Result<bool, WorthQueryProductBranchAdmissionDenial> {
        let selected = self.on_branch(branch).select(phase)?;
        let branch = selected.product().relational_basis().identity().branch_id();
        Ok(self
            .inner
            .runtime
            .bridge_ref()
            .ordinary()
            .writeback_source_is_on_branch(
                request,
                &TruthBranchIdentity::relational(branch.clone()),
            ))
    }
}
