use super::*;

impl RuntimeBridge {
    /// Creates a new runtime bridge builder.
    pub fn builder() -> RuntimeBridgeBuilder {
        RuntimeBridgeBuilder::new()
    }

    /// Returns the runtime policy frozen into this bridge instance.
    ///
    /// Reach for this when you need to explain or verify runtime-wide replay,
    /// diagnostics, or execution guarantees.
    pub fn policy(&self) -> &BridgeRuntimePolicy {
        &self.policy
    }

    /// Specialist ingress step that turns a route request into a committed-patch envelope.
    pub fn ingest_committed_patch(
        &self,
        request: BridgeRouteRequest,
        execution: worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<BridgeCommittedPatchEnvelope, BridgeRouteError> {
        Ok(
            crate::input::source::ingest_committed_patch(self, request, execution)?
                .envelope()
                .clone(),
        )
    }

    /// Plans one already-ingested committed-patch envelope with default mapping context.
    pub fn plan_envelope(
        &self,
        envelope: BridgeCommittedPatchEnvelope,
    ) -> Result<BridgePlannedRoute, BridgeRouteError> {
        self.plan_envelope_with_mapping_context(envelope, BridgeMappingContext::default())
    }

    /// Plans one already-ingested committed-patch envelope with explicit mapping context.
    pub fn plan_envelope_with_mapping_context(
        &self,
        envelope: BridgeCommittedPatchEnvelope,
        mapping_context: BridgeMappingContext,
    ) -> Result<BridgePlannedRoute, BridgeRouteError> {
        crate::routing::planning::plan_ingested_patch(
            self,
            crate::routing::IngestedBridgePatch::new(
                envelope,
                mapping_context,
                crate::routing::scope::RouteScope::begin(),
            ),
        )
    }

    /// Plans one committed patch through the routing substrate without delivering it.
    ///
    /// Prefer [`RuntimeBridge::route`] for ordinary work. This is the advanced
    /// door for callers that need to inspect or stage the planned route.
    pub fn plan_committed_patch(
        &self,
        request: BridgeRouteRequest,
        execution: worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<BridgePlannedRoute, BridgeRouteError> {
        self.plan_committed_patch_with_mapping_context(
            request,
            BridgeMappingContext::default(),
            execution,
        )
    }

    /// Plans one committed patch with explicit mapping context.
    pub fn plan_committed_patch_with_mapping_context(
        &self,
        request: BridgeRouteRequest,
        mapping_context: BridgeMappingContext,
        execution: worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<BridgePlannedRoute, BridgeRouteError> {
        let ingested = crate::input::source::ingest_committed_patch(self, request, execution)?;
        crate::routing::planning::plan_ingested_patch(
            self,
            ingested.with_mapping_context(mapping_context),
        )
    }

    /// Delivers one previously planned route to the configured compute sink.
    pub fn deliver_invalidation(
        &self,
        route: BridgePlannedRoute,
        execution: worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<BridgeRouteResult, BridgeDeliveryError> {
        crate::delivery::deliver_planned_route(self, route, execution)
    }

    /// Prepares a planned route for later delivery.
    pub fn prepare_delivery(&self, route: BridgePlannedRoute) -> BridgePreparedDeliveryRequest {
        crate::delivery::prepare_planned_route_for_delivery(route)
    }

    /// Delivers a previously prepared route.
    pub fn deliver_prepared(
        &self,
        prepared: BridgePreparedDeliveryRequest,
        execution: worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<BridgeRouteResult, BridgeDeliveryError> {
        crate::delivery::deliver_prepared_route(self, prepared, execution)
    }

    /// Prepares a signal evaluation request from a planned route.
    pub fn prepare_signal_evaluation(
        &self,
        route: BridgePlannedRoute,
        execution: worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<BridgeSignalEvaluationRequest, BridgeDeliveryError> {
        crate::delivery::prepare_signal_evaluation(self, route, execution)
    }

    /// Opens the standard diagnostics door for this bridge.
    ///
    /// The returned wrapper keeps the everyday, job-shaped helpers in front
    /// while still exposing retained diagnostic artifacts when needed.
    pub fn diagnostics(&self) -> BridgeDiagnostics<'_> {
        BridgeDiagnostics::new(&self.diagnostics)
    }
}

impl RuntimeBridge {}
