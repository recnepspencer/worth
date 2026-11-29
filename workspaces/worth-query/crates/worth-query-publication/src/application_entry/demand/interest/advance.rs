use super::*;
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase as AdvancementPhase;

impl<Schema, Demand> WorthQueryApplicationOutputDemandContinuation<Schema, Demand>
where
    Schema: ApplicationSchema + 'static,
    Demand: WorthQueryApplicationOutputDemand<Schema>,
    SourceValue<Schema, Demand>: 'static,
    SourceQuery<Schema, Demand>: 'static,
    <SourceBinding<Schema, Demand> as ApplicationQueryBinding<Schema>>::Input:
        ApplicationQueryIntent<Schema, Binding = SourceBinding<Schema, Demand>>,
    <SourceBinding<Schema, Demand> as ApplicationQueryBinding<Schema>>::ScopeBinding:
        ApplicationQueryScopeResolution<
            Schema,
            <SourceBinding<Schema, Demand> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
        >,
    SourceValue<Schema, Demand>:
        WorthQueryApplicationProjection<Schema, SourceQuery<Schema, Demand>> + Clone,
{
    pub fn settle(
        &mut self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        fresh_request: &crate::application_entry::WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> Result<
        WorthQueryApplicationOutputDemandProgress<SourceQuery<Schema, Demand>>,
        WorthQueryApplicationOutputDemandDenial,
    > {
        application
            .with_application_advancement(fresh_request.scope, |phase| {
                let mut remaining = self
                    .controls
                    .resolve(application.output_demand_resource_profile())
                    .settlement_attempts();
                loop {
                    if remaining == Some(0) {
                        break;
                    }
                    remaining = remaining.map(|steps| steps - 1);
                    let progress =
                        self.advance_in_advancement(&phase, application, fresh_request)?;
                    match progress {
                        WorthQueryApplicationOutputDemandProgress::Settled(_)
                        | WorthQueryApplicationOutputDemandProgress::Pending => {
                            return Ok(progress)
                        }
                        WorthQueryApplicationOutputDemandProgress::Progressed => {
                            if remaining == Some(0) {
                                return Ok(progress);
                            }
                        }
                    }
                }
                Ok(WorthQueryApplicationOutputDemandProgress::Pending)
            })
            .map_err(WorthQueryApplicationOutputDemandDenial::advancement)?
    }

    pub fn advance(
        &mut self,
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        fresh_request: &crate::application_entry::WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> Result<
        WorthQueryApplicationOutputDemandProgress<SourceQuery<Schema, Demand>>,
        WorthQueryApplicationOutputDemandDenial,
    > {
        application
            .with_application_advancement(fresh_request.scope, |phase| {
                self.advance_in_advancement(&phase, application, fresh_request)
            })
            .map_err(WorthQueryApplicationOutputDemandDenial::advancement)?
    }

    /// Continue the original demand under a caller-funded advancement and fresh request.
    pub fn advance_in_advancement(
        &mut self,
        phase: &AdvancementPhase<'_>,
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        fresh_request: &crate::application_entry::WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> Result<
        WorthQueryApplicationOutputDemandProgress<SourceQuery<Schema, Demand>>,
        WorthQueryApplicationOutputDemandDenial,
    > {
        if self.closed {
            return Err(WorthQueryApplicationOutputDemandDenial::Closed);
        }
        if !std::ptr::eq(application, fresh_request.application) {
            return Err(WorthQueryApplicationOutputDemandDenial::FreshRequestMismatch);
        }
        let _controls = self.controls;
        let progress = if let Some((identity, revision)) = &self.selected_program {
            application.advance_selected_program_output_demand_from_retained(
                phase,
                &worth_query_execution::publication_boundary::program_publication_access(),
                &mut self.admitted,
                fresh_request.principal,
                fresh_request.scope,
                fresh_request.branch,
                identity.clone(),
                *revision,
            )
        } else {
            application.advance_output_demand_from_retained(
                phase,
                &mut self.admitted,
                fresh_request.principal,
                fresh_request.scope,
                fresh_request.branch,
            )
        }
        .map_err(|denial| match denial.kind() {
            worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::Superseded
                =>
            {
                WorthQueryApplicationOutputDemandDenial::Superseded
            }
            worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ObligationPublication(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::DurableStateAdmission(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ExecutionRequest(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::UnobservedWrite(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::SourceQueryInstallation(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ManagedIndexSourceDenied
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ManagedSourceExpansionUnsupported
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::SourcePrincipal(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::SourceScope(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::SourceQueryAdmission(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::SourceQueryExecution(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ForeignSource
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::MissingApplicableProducer
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::AmbiguousApplicableProducer
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ProducerUnavailable
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ManagedCleanupRequired(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ProducerDomainDenied
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::DiscoveryConnection(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::RequestAuthorization(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ProductSelection(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::SchedulingRejected
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::SchedulingDeferred
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::CurrentPublication(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::CurrentControlBusy
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::PublicationStale
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::NoEffect
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::Cancelled
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::TimedOut
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ProducerRouteRoundBudgetExceeded { .. }
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ProducerAttemptRoundBudgetExceeded { .. }
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::WorkBudgetExceeded
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::RetentionBudgetExceeded
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::PublicationCapacityExceeded
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ForeignDemand
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::RequiredSuccessorStateUnavailable
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ForeignSettlement
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::RetainedVerificationFactUnavailable(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::SettlementProvenance(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::IncompleteDependencyCoverage
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::Closed
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::AuthoredStageRefused { .. }
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ConflictingIntent { .. }
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::DuplicatePerformedSource
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::CyclicRequiredOutputOccurrences { .. }
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::SupersededSelectionDropped { .. }
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::RequiredOutputParentUnavailable { .. }
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::BridgeConditional(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ProductDelivery(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::CorrespondenceDelivery(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::WorldRecovery(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::RecoveryPublication(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::ObservationRead(_)
                | worth_query_execution::facade::primary_graph::WorthQueryOutputDemandDenialKind::PublicationReceipt(_) => WorthQueryApplicationOutputDemandDenial::Demand(denial),
        })?;
        match progress {
            WorthQueryOutputDemandAdvance::Progressed => {
                Ok(WorthQueryApplicationOutputDemandProgress::Progressed)
            }
            WorthQueryOutputDemandAdvance::Pending => {
                Ok(WorthQueryApplicationOutputDemandProgress::Pending)
            }
            WorthQueryOutputDemandAdvance::Settled(receipt) => {
                Ok(WorthQueryApplicationOutputDemandProgress::Settled(
                    WorthQueryApplicationOutputDemandSettlement::new(
                        receipt,
                        self.admitted.observed_source().clone(),
                    ),
                ))
            }
        }
    }
}

impl<Schema, Demand> WorthQueryApplicationOutputDemandHandle<'_, Schema, Demand>
where
    Schema: ApplicationSchema + 'static,
    Demand: WorthQueryApplicationOutputDemand<Schema>,
    SourceValue<Schema, Demand>: 'static,
    SourceQuery<Schema, Demand>: 'static,
    <SourceBinding<Schema, Demand> as ApplicationQueryBinding<Schema>>::Input:
        ApplicationQueryIntent<Schema, Binding = SourceBinding<Schema, Demand>>,
    <SourceBinding<Schema, Demand> as ApplicationQueryBinding<Schema>>::ScopeBinding:
        ApplicationQueryScopeResolution<
            Schema,
            <SourceBinding<Schema, Demand> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
        >,
    SourceValue<Schema, Demand>:
        WorthQueryApplicationProjection<Schema, SourceQuery<Schema, Demand>> + Clone,
{
    /// Borrows this demand's actual pending producer cleanup without transferring authority.
    pub fn managed_cleanup_failure(
        &mut self,
    ) -> Option<&worth_query_execution::facade::primary_graph::WorthQueryMutationCleanupFailure>
    {
        self.continuation.managed_cleanup_failure()
    }
    /// Discharges failed native producer cleanup without reporting output settlement.
    pub fn release_managed_cleanup(
        &mut self,
        request: &crate::application_entry::WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> Result<
        Option<
            worth_query_execution::facade::primary_graph::WorthQueryApplicationManagedCleanupReceipt,
        >,
        WorthQueryApplicationOutputDemandDenial,
    >{
        self.continuation
            .release_managed_cleanup(self.application, request)
    }
    pub fn settle(
        &mut self,
        fresh_request: &crate::application_entry::WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> Result<
        WorthQueryApplicationOutputDemandProgress<SourceQuery<Schema, Demand>>,
        WorthQueryApplicationOutputDemandDenial,
    > {
        self.continuation.settle(self.application, fresh_request)
    }
    pub fn advance(
        &mut self,
        fresh_request: &crate::application_entry::WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> Result<
        WorthQueryApplicationOutputDemandProgress<SourceQuery<Schema, Demand>>,
        WorthQueryApplicationOutputDemandDenial,
    > {
        self.continuation.advance(self.application, fresh_request)
    }
}
