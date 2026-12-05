//! Phase-isolated helpers keeping home-retirement frames bounded.
use super::*;
use worth_query_execution_contracts::facade::WorthQueryOperationHomeRetirementDenial;
mod coupled_output;
use coupled_output::coupled_output_retirement_denial;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[inline(never)]
    pub(super) fn preflight_cleanup_and_handlers(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), WorthQueryHomeRetirementDenial> {
        request
            .consult()
            .map_err(WorthQueryHomeRetirementDenial::Execution)?;
        self.inner
            .settle_recovery_custody(request)
            .map_err(WorthQueryHomeRetirementDenial::RecoveryCustody)?;
        let operations = self
            .conditional_cleanup
            .routes
            .operations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .snapshot();
        operations.handoff_to_home(request, self)?;
        self.conditional_cleanup
            .resources
            .handoff_home(self, request)?;
        use worth_query_execution_runtime::facade::ports::ExecutionRuntimeManagedRunCustodyPort as _;
        self.inner
            .execution()
            .managed_run_custody()
            .flush(request)
            .map_err(WorthQueryHomeRetirementDenial::ManagedCleanup)?;
        if let Some(support) = self.installed_program_support() {
            support
                .lifecycle()
                .preflight_resource_close(request)
                .map_err(WorthQueryHomeRetirementDenial::ManagedCleanup)?;
            support
                .lifecycle()
                .preflight_managed_run_close(request)
                .map_err(WorthQueryHomeRetirementDenial::ManagedCleanup)?;
            support
                .lifecycle()
                .preflight_managed_cleanup_close(request)
                .map_err(WorthQueryHomeRetirementDenial::ManagedCleanup)?;
        }
        self.inner
            .mutation_handlers
            .preflight_home_retirement(request)?;
        self.conditional_cleanup.preflight_home_retirement(request)
    }

    #[inline(never)]
    pub(super) fn preflight_producers_and_dispatch(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<
        (
            crate::domain_computation::application_aftermath::dispatch_journal::QueryDispatchCloseCustody,
            crate::domain_computation::primary_graph::application_runtime::inbound_publication::InstalledTransportCloseCustody,
        ),
        WorthQueryHomeRetirementDenial,
    >{
        if !self.inner.installed_producers.is_empty() {
            self.inner
                .flush_pending_coupled_outputs(request)
                .map_err(|denial| coupled_output_retirement_denial(denial, || request.consult()))?;
            let history = self
                .installed_program_support()
                .map(|support| support.obligation_history());
            self.inner
                .outputs
                .output_demands
                .reclaim_home_retirement_cache(history.as_deref(), request)?;
            self.inner
                .installed_producers
                .preflight_home_retirement(request)?;
            self.inner
                .outputs
                .output_demands
                .preflight_home_retirement()?;
        }
        self.inner
            .installed_conditionals
            .preflight_home_retirement((&self.inner.bridge).conditional_owner())?;
        // Every recorded attempt owns its one durable observation before close.
        let dispatch_custody = self
            .inner
            .aftermath
            .dispatch_journal
            .settle_for_close(request)
            .map_err(WorthQueryHomeRetirementDenial::DispatchCustody)?;
        if (&self.inner.aftermath.dispatch_journal).is_durable() {
            self.inner
                .primary_provider
                .protect_dispatch_originals_for_close(
                    request,
                    &self
                        .inner
                        .product_runtime
                        .owner_ref()
                        .history_custody_port(),
                )?;
        }
        self.inner
            .primary_provider
            .settle_correction_pins_for_close(
                request,
                &self.inner.product_runtime.owner_ref().inspection_port(),
            )
            .map_err(WorthQueryHomeRetirementDenial::CorrectionMaterial)?;
        let transport = self
            .inner
            .aftermath
            .transport_completion_custody
            .try_lock()
            .map_err(|_| {
                WorthQueryHomeRetirementDenial::Busy(
                    WorthQueryHomeRetirementOwner::PublicationReceipts,
                )
            })?
            .preflight_home_retirement(request, &self.inner.aftermath.dispatch_journal)?;
        self.preflight_inbound_home_retirement(request)?;
        self.preflight_supplied_home_owners()?;
        Ok((dispatch_custody, transport))
    }

    #[inline(never)]
    pub(super) fn preflight_provider_and_bridge(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        dispatch_custody: crate::domain_computation::application_aftermath::dispatch_journal::QueryDispatchCloseCustody,
        transport: &crate::domain_computation::primary_graph::application_runtime::inbound_publication::InstalledTransportCloseCustody,
    ) -> Result<(), WorthQueryHomeRetirementDenial> {
        {
            let fields = &mut *self.inner;
            let authority = &mut fields.graph_participation;
            let provider = &fields.primary_provider;
            authority
                .as_mut()
                .expect("serving participation remains owned")
                .preflight(provider)?;
        }
        self.inner
            .mutation_projection
            .preflight_home_retirement(request)?;
        self.inner
            .granular_invalidation
            .preflight_home_retirement(request)?;
        if let Some(maintenance) = self
            .inner
            .product_runtime
            .home_maintenance_slot_mut()
            .as_mut()
        {
            let adapter = std::sync::Arc::get_mut(maintenance)
                .ok_or(WorthQueryHomeRetirementDenial::Busy(
                    WorthQueryHomeRetirementOwner::HomeMaintenance,
                ))?
                .as_any_mut()
                .downcast_mut::<crate::domain_computation::execution_runtime::product_world::HomeMaintenanceAdapter>()
                .ok_or(WorthQueryHomeRetirementDenial::Unsupported(
                    WorthQueryHomeRetirementOwner::HomeMaintenance,
                ))?;
            std::sync::Arc::get_mut(adapter.inner_mut())
                .ok_or(WorthQueryHomeRetirementDenial::Busy(
                    WorthQueryHomeRetirementOwner::HomeMaintenance,
                ))?
                .preflight_home_retirement(request)
                .map_err(|stop| match stop {
                    WorthQueryOperationHomeRetirementDenial::Busy => {
                        WorthQueryHomeRetirementDenial::Busy(
                            WorthQueryHomeRetirementOwner::HomeMaintenance,
                        )
                    }
                    WorthQueryOperationHomeRetirementDenial::Unsupported => {
                        WorthQueryHomeRetirementDenial::Unsupported(
                            WorthQueryHomeRetirementOwner::HomeMaintenance,
                        )
                    }
                    WorthQueryOperationHomeRetirementDenial::Execution(cause) => {
                        WorthQueryHomeRetirementDenial::Execution(cause)
                    }
                })?;
        }
        {
            let fields = &mut *self.inner;
            let execution = fields.execution_owner.as_ref();
            let bridge = &mut fields.bridge;
            let graph = execution
                .expect("same serving execution")
                .primary_graph()
                .expect("same serving graph");
            graph.with_runtime(request, |native| {
                bridge.preflight_home_retirement(request, native)
            })?;
        }
        // The actual source owner, not the durable roster, decides whether
        // its Native handle/subscription/head custody has a consuming path.
        self.inner
            .primary_graph()
            .expect("an installed application owns its original primary graph")
            .preflight_home_retirement(request)
            .map_err(WorthQueryHomeRetirementDenial::from)?;
        // Run provider preflight last: detaching hot coupled-completion receipt
        // caches only succeeds once every other owner is already quiescent.
        self.inner
            .primary_provider
            .preflight(request, dispatch_custody, transport)
            .map_err(Into::into)
    }
}

impl<Schema: ApplicationSchema> RetiringPrimaryGraphRuntime<Schema> {
    #[inline(never)]
    pub(super) fn advance_custody_stages(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        native: &worth_relational::facade::runtime::RelationalRuntime,
    ) -> Result<Progress, WorthQueryHomeRetirementDenial> {
        let progress = match self.stage {
            QueryRetirementStage::Handlers => self
                .runtime
                .inner
                .mutation_handlers
                .advance_home_retirement(&mut self.handlers, request)?,
            QueryRetirementStage::InboundCustody => self
                .runtime
                .inner
                .aftermath
                .inbound_custody
                .try_lock()
                .map_err(|_| {
                    WorthQueryHomeRetirementDenial::Busy(
                        WorthQueryHomeRetirementOwner::PublicationReceipts,
                    )
                })?
                .advance_home_retirement(request, native)?,
            QueryRetirementStage::TransportCustody => self
                .runtime
                .inner
                .aftermath
                .transport_completion_custody
                .try_lock()
                .map_err(|_| {
                    WorthQueryHomeRetirementDenial::Busy(
                        WorthQueryHomeRetirementOwner::PublicationReceipts,
                    )
                })?
                .advance_home_retirement(request, native)?,
            QueryRetirementStage::Participation => {
                let fields = &mut *self.runtime.inner;
                let authority = &mut fields.graph_participation;
                let provider = &fields.primary_provider;
                authority
                    .as_mut()
                    .expect("serving participation remains owned")
                    .advance(request, provider)?
            }
            _ => unreachable!("custody stages only"),
        };
        Ok(progress)
    }

    #[inline(never)]
    pub(super) fn advance_provider_and_output_stages(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        native: &worth_relational::facade::runtime::RelationalRuntime,
    ) -> Result<Progress, WorthQueryHomeRetirementDenial> {
        let progress = match self.stage {
            // The quiesced checkpoint already captured authored definitions.
            // Installed projection authorities share the original graph source;
            // release them before consuming source shares so the final source
            // retirement owns the Native subscription detach.
            QueryRetirementStage::InstalledConditionals => {
                request
                    .consult()
                    .map_err(WorthQueryHomeRetirementDenial::Execution)?;
                self.runtime.inner.installed_conditionals = Default::default();
                self.runtime.release_query_conditional_bindings();
                Progress::Complete
            }
            QueryRetirementStage::RecoveredOutputs => {
                self.runtime
                    .inner
                    .outputs
                    .recovered_outputs
                    .retire_home_observations(request)?;
                Progress::Complete
            }
            QueryRetirementStage::Provider => self
                .runtime
                .inner
                .primary_provider
                .advance(request, native)?,
            QueryRetirementStage::Projection => self
                .runtime
                .inner
                .mutation_projection
                .advance_home_retirement(request, native)?,
            QueryRetirementStage::Granular => self
                .runtime
                .inner
                .granular_invalidation
                .advance_home_retirement(request, native)?,
            _ => unreachable!("provider and output stages only"),
        };
        Ok(progress)
    }

    #[inline(never)]
    pub(super) fn advance_graph_and_bridge_stages(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        native: &worth_relational::facade::runtime::RelationalRuntime,
        bridge_owner: &crate::domain_computation::primary_graph::managed_bridge::conditional_owner::ConditionalOwner,
    ) -> Result<Progress, WorthQueryHomeRetirementDenial> {
        let progress = match self.stage {
            QueryRetirementStage::ProductSource => {
                request
                    .consult()
                    .map_err(WorthQueryHomeRetirementDenial::Execution)?;
                let source = self
                    .runtime
                    .inner
                    .product_runtime
                    .source_slot_mut()
                    .take()
                    .expect("same original product source");
                match source.try_retire_alias_for_request(request, native) {
                    Ok(retired) => self.retired_product_source = Some(retired),
                    Err((source, cause)) => {
                        *self.runtime.inner.product_runtime.source_slot_mut() = Some(source);
                        return Err(WorthQueryHomeRetirementDenial::NativeAlias(cause));
                    }
                }
                Progress::Complete
            }
            QueryRetirementStage::ServingGraph => self
                .runtime
                .inner
                .execution_mut()
                .primary_graph_mut()
                .expect("same original serving graph")
                .advance_home_retirement(request, native)?,
            QueryRetirementStage::Bridge => {
                self.runtime
                    .inner
                    .bridge
                    .advance_home_retirement(request, native, bridge_owner)?
            }
            _ => unreachable!("graph and bridge stages only"),
        };
        Ok(progress)
    }
}
