//! Stage a writeback only from an admitted, verified resource result.
use super::*;
use crate::domain_computation::primary_graph::application_resource::{
    value_capture::with_scalar, WorthQueryResourceFrameKind,
};
use worth_query_declaration::facade::application_schema::ApplicationScalarValueBinding;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_runtime_bridge::facade::{
    BridgeAsyncWritebackAdmissionRequest, BridgeAsyncWritebackRejection,
    BridgeWritebackEffectIntent, BridgeWritebackFeedbackContext, PreparedBridgeAsyncWriteback,
    TruthBranchIdentity, TruthCommitIdentity,
};

#[derive(Debug)]
pub enum WorthQueryResourceWritebackDenial {
    Resource(WorthQueryResourceActionDenial),
    PreviewOrigin,
    StaleSource,
    Bridge(BridgeAsyncWritebackRejection),
}

impl<Schema: ApplicationSchema> WorthQueryApplicationResourcesRequest<'_, '_, '_, Schema> {
    /// Admits the Result facet and stages a typed patch from the verified scalar
    /// and the same completion that committed it. Dispatch occurs after the
    /// resource row, Signal view and request scope have been released.
    pub fn prepare_result_writeback<Binding: ApplicationResourceBinding<Schema>>(
        &self,
        selector: &WorthQueryApplicationResourceReceipt<Schema, Binding>,
        feedback: Option<BridgeWritebackFeedbackContext>,
        map: impl FnOnce(
            &<Binding::ResultBinding as ApplicationScalarValueBinding>::Value,
        ) -> Option<BridgeWritebackEffectIntent>,
    ) -> Result<Option<PreparedBridgeAsyncWriteback>, WorthQueryResourceWritebackDenial> {
        self.prepare_result_writeback_using(selector, feedback, |_, _, _| Ok(None), map)
    }

    /// Governing the source Result facet is independent of the target action grant.
    pub fn prepare_result_writeback_governed<Binding, Capability, Operation, Input>(
        &self,
        selector: &WorthQueryApplicationResourceReceipt<Schema, Binding>,
        capability: WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            Capability,
            Operation,
            Input,
        >,
        feedback: Option<BridgeWritebackFeedbackContext>,
        map: impl FnOnce(
            &<Binding::ResultBinding as ApplicationScalarValueBinding>::Value,
        ) -> Option<BridgeWritebackEffectIntent>,
    ) -> Result<Option<PreparedBridgeAsyncWriteback>, WorthQueryResourceWritebackDenial>
    where
        Binding: ApplicationResourceBinding<Schema>,
        Input:
            ApplicationCapabilityRequest<Schema, Capability, Scope = AccessScope<Schema, Binding>>,
    {
        self.prepare_result_writeback_using(
            selector,
            feedback,
            |installed, principal, scope| self.pending(installed, principal, scope, capability),
            map,
        )
    }

    fn prepare_result_writeback_using<Binding: ApplicationResourceBinding<Schema>>(
        &self,
        selector: &WorthQueryApplicationResourceReceipt<Schema, Binding>,
        feedback: Option<BridgeWritebackFeedbackContext>,
        pending: impl FnOnce(
            &InstalledResourceBinding<Schema, Binding>,
            EntityId,
            EntityId,
        ) -> Result<
            Option<WorthQueryPendingApplicationQueryGovernance>,
            ResourceCause,
        >,
        map: impl FnOnce(
            &<Binding::ResultBinding as ApplicationScalarValueBinding>::Value,
        ) -> Option<BridgeWritebackEffectIntent>,
    ) -> Result<Option<PreparedBridgeAsyncWriteback>, WorthQueryResourceWritebackDenial> {
        use WorthQueryResourceWritebackDenial as Denial;
        self.inspect(
            selector,
            Purpose::Result,
            pending,
            |execution, row, selected| {
                if selected.product_branch() != self.runtime.current_world() {
                    return Ok(Err(Denial::PreviewOrigin));
                }
                let Some(result) = row
                    .occurrence()
                    .result
                    .as_ref()
                    .filter(|value| value.kind == WorthQueryResourceFrameKind::Result)
                else {
                    return Ok(Ok(None));
                };
                let Some(completion) = &result.writeback_source else {
                    return Ok(Ok(None));
                };
                let original = completion
                    .request_identity()
                    .basis_binding()
                    .truth_view_basis();
                let relational = selected.relational_basis().observation();
                let branch =
                    TruthBranchIdentity::relational(relational.identity().branch_id().clone());
                if original.truth_branch_identity() != Some(&branch)
                    || original.truth_commit_identity().copied()
                        != relational.commit_id().map(TruthCommitIdentity::relational)
                {
                    return Ok(Err(Denial::StaleSource));
                }
                let effect =
                    with_scalar::<Binding::ResultBinding, _>(execution, &result.value.value, map)
                        .map_err(ResourceCause::Value)?;
                let Some(effect) = effect else {
                    return Ok(Ok(None));
                };
                let mut request = BridgeAsyncWritebackAdmissionRequest::authoritative_commit(
                    completion,
                    effect,
                    original.clone(),
                );
                if let Some(feedback) = feedback {
                    request = request.with_feedback(feedback);
                }
                let prepared = self
                    .runtime
                    .inner
                    .runtime
                    .bridge_ref()
                    .conditional()
                    .with_view(selected.signal_basis(), |bridge| {
                        bridge.prepare_owned_async_writeback(request)
                    })
                    .map_err(ResourceCause::Bridge)?;
                Ok(prepared.map(Some).map_err(Denial::Bridge))
            },
        )
        .map_err(Denial::Resource)?
    }
}
