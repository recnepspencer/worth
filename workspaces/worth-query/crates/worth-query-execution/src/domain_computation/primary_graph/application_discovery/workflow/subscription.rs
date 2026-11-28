//! Governed dependency marks on the existing native envelope and canonical touched-fact stream.
use super::admission::WorthQueryWorkflowReadDenial as Denial;
use super::*;
use crate::domain_computation::primary_graph::application_installation::WorthQueryWorkflowVocabulary;
use crate::domain_computation::primary_graph::WorthQueryAdvancementPhase;
use crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_program::ApplicationWorkflowReadBinding;
use worth_query_declaration::facade::application_program::ApplicationWorkflowReadRoute;
use worth_query_declaration::facade::application_program::ApplicationWorkflowSpec;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::publication::PatchStreamPosition;
use worth_relational::facade::publication::{CommitTouchEntities, CommitTouchInterest};
use worth_runtime_bridge::facade::{
    BackpressurePosture, BridgeLiveDeliveryCause, BridgeLiveSubscriptionOptions,
    BridgeLiveTouchDenial, BridgeLiveTouchScope, BridgeScopedPublicationRequest,
    BridgeScopedPublicationSubscription, BridgeScopedTouchRequest, DeliveryCoalescing,
};
/// Coarse invalidation of an immutable view. No mark refreshes its retained data or grants authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryWorkflowHistoryMark {
    Pending,
    Changed,
    Overflow,
    Closed,
}
/// Same native subscription/cursor/overflow/drop custody as the existing live envelope.
/// Fresh disclosure is required to observe every mark; no original grant is retained.
pub struct WorthQueryWorkflowHistorySubscription {
    target: WorthQueryWorkflowReadTarget,
    support: [u8; 32],
    subscription: Option<BridgeScopedPublicationSubscription>,
    touches: Option<PatchStreamPosition>,
    discontinuous: bool,
}
impl WorthQueryWorkflowHistorySubscription {
    pub fn basis(&self) -> &WorthQueryWorkflowReadBasis {
        self.target.basis()
    }
    /// Releases only subscription custody. This neither closes nor advances a workflow.
    pub fn close(mut self) {
        self.subscription.take();
    }
}
impl<S: ApplicationSchema> WorthQuerySelectedProductOperation<'_, S> {
    /// Opens after fresh disclosure, retaining a locator and native subscription rather than a permit.
    pub fn subscribe_workflow_history<W, B>(
        &self,
        data: &WorthQuerySelectedProductOperation<'_, S>,
        phase: &WorthQueryAdvancementPhase<'_>,
        vocabulary: &WorthQueryWorkflowVocabulary<'_, S, W>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        input: B::Input,
        request: &WorthQueryRequestScope,
        target: &WorthQueryWorkflowReadTarget,
    ) -> Result<WorthQueryWorkflowHistorySubscription, Denial>
    where
        W: ApplicationWorkflowSpec<Schema = S>,
        B: ApplicationWorkflowReadBinding<S>,
    {
        let support = self.admit_history_interest::<W, B>(
            data, phase, vocabulary, principal, input, request, target,
        )?;
        let execution = phase
            .execution_request_for(self.application().inner.runtime.product_runtime_ref())
            .map_err(Denial::Phase)?;
        let bridge = self.application().inner.runtime.bridge_ref().ordinary();
        let basis = data.product().relational_basis().observation();
        let touches = basis
            .commit_id()
            .map(|commit| bridge.touch_position_of(commit))
            .transpose()
            .map_err(history_touch_denial)?;
        let subscription = bridge
            .subscribe_scoped_publications(
                &execution,
                BridgeScopedPublicationRequest {
                    branch: basis.identity().branch_id(),
                    after: touches,
                    scope: history_scope(target),
                    delivery: BridgeLiveSubscriptionOptions {
                        coalescing: DeliveryCoalescing::BoundedBatch(64),
                        backpressure: BackpressurePosture::OverflowMarker,
                    },
                    wake: None,
                },
            )
            .map_err(history_touch_denial)?;
        Ok(WorthQueryWorkflowHistorySubscription {
            target: target.clone(),
            support,
            subscription: Some(subscription),
            touches,
            discontinuous: touches.is_none(),
        })
    }
    /// Reads delivered marks only after current security admission; refusal leaves all cursor custody intact.
    pub fn poll_workflow_history<W, B>(
        &self,
        data: &WorthQuerySelectedProductOperation<'_, S>,
        phase: &WorthQueryAdvancementPhase<'_>,
        vocabulary: &WorthQueryWorkflowVocabulary<'_, S, W>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        input: B::Input,
        request: &WorthQueryRequestScope,
        interest: &mut WorthQueryWorkflowHistorySubscription,
    ) -> Result<WorthQueryWorkflowHistoryMark, Denial>
    where
        W: ApplicationWorkflowSpec<Schema = S>,
        B: ApplicationWorkflowReadBinding<S>,
    {
        let support = self.admit_history_interest::<W, B>(
            data,
            phase,
            vocabulary,
            principal,
            input,
            request,
            &interest.target,
        )?;
        if support != interest.support {
            return Err(Denial::PolicyMismatch);
        }
        let execution = phase
            .execution_request_for(self.application().inner.runtime.product_runtime_ref())
            .map_err(Denial::Phase)?;
        execution.consult().map_err(Denial::Work)?;
        let Some(subscription) = interest.subscription.as_ref() else {
            return Ok(WorthQueryWorkflowHistoryMark::Closed);
        };
        let consumer = subscription.consumer();
        let delivered = consumer.read();
        if delivered.as_ref().is_some_and(|batch| {
            batch.missed() != Default::default()
                || batch.deliveries().iter().any(|delivery| {
                    matches!(
                        delivery.cause(),
                        BridgeLiveDeliveryCause::RefreshRequired { .. }
                    )
                })
        }) {
            interest.discontinuous = true;
        }
        if interest.discontinuous {
            return Ok(WorthQueryWorkflowHistoryMark::Overflow);
        }
        let bridge = self.application().inner.runtime.bridge_ref().ordinary();
        let basis = self.product().relational_basis().observation();
        let through = basis
            .commit_id()
            .map(|commit| bridge.touch_position_of(commit))
            .transpose()
            .map_err(history_touch_denial)?
            .unwrap_or(PatchStreamPosition(0));
        let batch = bridge
            .observe_scoped_touches_after(
                &execution,
                BridgeScopedTouchRequest {
                    branch: basis.identity().branch_id(),
                    after: interest.touches,
                    through: Some(through),
                    maximum_commits: 1,
                    scope: history_scope(&interest.target),
                },
            )
            .map_err(history_touch_denial)?;
        if batch.window_gap {
            interest.discontinuous = true;
            return Ok(WorthQueryWorkflowHistoryMark::Overflow);
        }
        interest.touches = batch.through_position;
        if let Some(delivered) = delivered.as_ref() {
            let _ = consumer.acknowledge(delivered);
        }
        if !batch.matched_commits().is_empty() {
            Ok(WorthQueryWorkflowHistoryMark::Changed)
        } else if consumer.is_closed() {
            Ok(WorthQueryWorkflowHistoryMark::Closed)
        } else {
            Ok(WorthQueryWorkflowHistoryMark::Pending)
        }
    }
    fn admit_history_interest<W, B>(
        &self,
        data: &WorthQuerySelectedProductOperation<'_, S>,
        phase: &WorthQueryAdvancementPhase<'_>,
        vocabulary: &WorthQueryWorkflowVocabulary<'_, S, W>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        input: B::Input,
        request: &WorthQueryRequestScope,
        target: &WorthQueryWorkflowReadTarget,
    ) -> Result<[u8; 32], Denial>
    where
        W: ApplicationWorkflowSpec<Schema = S>,
        B: ApplicationWorkflowReadBinding<S>,
    {
        if !std::ptr::eq(vocabulary.runtime(), self.application()) {
            return Err(Denial::PolicyMismatch);
        }
        let workflow = vocabulary.workflow_spec_for(self);
        let binding = workflow
            .resolve_read_binding::<B>(
                self.application().installed_schema(),
                ApplicationWorkflowReadRoute::Subject,
            )
            .map_err(Denial::Installation)?;

        target.admit(self, data, phase, &binding, principal, input, request)?;
        Ok(*workflow.support_identity_bytes())
    }
}

fn history_scope(target: &WorthQueryWorkflowReadTarget) -> BridgeLiveTouchScope<'_> {
    BridgeLiveTouchScope::Scoped(CommitTouchInterest::Entities(CommitTouchEntities::Slice(
        target.dependencies.elements(),
    )))
}

fn history_touch_denial(cause: BridgeLiveTouchDenial) -> Denial {
    match cause {
        BridgeLiveTouchDenial::Native(cause) => cause
            .as_request_denial()
            .map_or(Denial::Corrupt, Denial::Work),
        _ => Denial::Corrupt,
    }
}
