use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema + 'static,
{
    /// A required caller settles first; the request work it leaves over is
    /// spent progressing other dirty required records from the shared queue.
    pub fn advance_output_demand<Family>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,

        demand: &mut WorthQueryAdmittedOutputDemand<Schema, Family>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request_scope: &WorthQueryRequestScope,
        delivery_branch: crate::basis::WorthQueryProductBranch,
        disclosure: crate::domain_computation::primary_graph::WorthQueryApplicationOutputDemandSource<
            FamilySourceQuery<Schema, Family>,
            FamilySourceValue<Schema, Family>,
        >,
    ) -> Result<WorthQueryOutputDemandAdvance, WorthQueryOutputDemandDenial>
    where
        Family: WorthQueryProducerOutputFamily<Schema>,
        FamilySourceValue<Schema, Family>: 'static,
        FamilySourceQuery<Schema, Family>: 'static,
    {
        let execution = execution_request_for(phase, &self.product_runtime).map_err(|cause| {
            denial(
                WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()),
                "foreign advancement phase",
            )
        })?;
        self.readmit_recorded_prerequisites(
            &execution,
            principal,
            request_scope,
            demand.interest.as_ref(),
        )?;
        self.advance_as_caller(&execution, demand, |demand, performed| {
            self.advance_output_demand_with_commit_authority(
                &execution,
                phase,
                demand,
                principal,
                request_scope,
                delivery_branch,
                disclosure,
                WorthQueryProducerCommitAuthority::Ordinary.into(),
                performed,
            )
        })
    }

    /// Reenter the admitted demand's frozen source selector, parameters and
    /// scope only if its existing Ready cannot be certified on this call.
    pub fn advance_output_demand_from_retained<Family>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,

        demand: &mut WorthQueryAdmittedOutputDemand<Schema, Family>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request_scope: &WorthQueryRequestScope,
        delivery_branch: crate::basis::WorthQueryProductBranch,
    ) -> Result<WorthQueryOutputDemandAdvance, WorthQueryOutputDemandDenial>
    where
        Family: WorthQueryProducerOutputFamily<Schema>,
        FamilySourceValue<Schema, Family>:
            crate::domain_computation::primary_graph::WorthQueryApplicationProjection<
                    Schema,
                    FamilySourceQuery<Schema, Family>,
                > + 'static,
        FamilySourceQuery<Schema, Family>: 'static,
    {
        let execution = execution_request_for(phase, &self.product_runtime).map_err(|cause| {
            denial(
                WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()),
                "foreign advancement phase",
            )
        })?;
        self.readmit_recorded_prerequisites(
            &execution,
            principal,
            request_scope,
            demand.interest.as_ref(),
        )?;
        self.advance_as_caller(&execution, demand, |demand, performed| {
            self.advance_retained_with_commit_authority(
                &execution,
                phase,
                demand,
                principal,
                request_scope,
                delivery_branch,
                WorthQueryProducerCommitAuthority::Ordinary.into(),
                performed,
            )
        })
    }

    /// Reenter the frozen source under the commit authority the demand was
    /// issued with, on the caller's request meter.
    pub fn advance_retained_with_commit_authority<Family>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,

        demand: &mut WorthQueryAdmittedOutputDemand<Schema, Family>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request_scope: &WorthQueryRequestScope,
        delivery_branch: crate::basis::WorthQueryProductBranch,
        commit_authority: worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::WorthQueryProducerCommitAuthority,

        performed: &std::cell::RefCell<PerformedMembers>,
    ) -> Result<WorthQueryOutputDemandAdvance, WorthQueryOutputDemandDenial>
    where
        Family: WorthQueryProducerOutputFamily<Schema>,
        FamilySourceValue<Schema, Family>:
            crate::domain_computation::primary_graph::WorthQueryApplicationProjection<
                    Schema,
                    FamilySourceQuery<Schema, Family>,
                > + 'static,
        FamilySourceQuery<Schema, Family>: 'static,
    {
        self.advance_output_demand_with_prepared_source(
            execution,
            phase,
            demand,
            principal,
            request_scope,
            delivery_branch,
            |retained| {
                retained_read::read_retained_source::<Schema, Family>(
                    execution,
                    self,
                    retained,
                    principal,
                    request_scope,
                    delivery_branch,
                )
                .map(Some)
            },
            commit_authority,
            performed,
        )
    }

    pub fn advance_program_output_demand<Family>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,

        demand: &mut WorthQueryAdmittedOutputDemand<Schema, Family>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request_scope: &WorthQueryRequestScope,
        delivery_branch: crate::basis::WorthQueryProductBranch,
        disclosure: crate::domain_computation::primary_graph::WorthQueryApplicationOutputDemandSource<
            FamilySourceQuery<Schema, Family>,
            FamilySourceValue<Schema, Family>,
        >,
    ) -> Result<WorthQueryOutputDemandAdvance, WorthQueryOutputDemandDenial>
    where
        Family: WorthQueryProducerOutputFamily<Schema>,
        FamilySourceValue<Schema, Family>: 'static,
        FamilySourceQuery<Schema, Family>: 'static,
    {
        execution_request_for(phase, &self.product_runtime).map_err(|cause| {
            denial(
                WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()),
                "the phase belongs to another installed runtime",
            )
        })?;
        self.readmit_recorded_prerequisites(
            execution,
            principal,
            request_scope,
            demand.interest.as_ref(),
        )?;
        self.advance_as_caller(execution, demand, |demand, performed| {
            self.advance_output_demand_with_commit_authority(
                execution,
                phase,
                demand,
                principal,
                request_scope,
                delivery_branch,
                disclosure,
                WorthQueryProducerCommitAuthority::ProgramOutput.into(),
                performed,
            )
        })
    }

    pub fn advance_as_caller<Family>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        demand: &mut WorthQueryAdmittedOutputDemand<Schema, Family>,
        advance: impl FnOnce(
            &mut WorthQueryAdmittedOutputDemand<Schema, Family>,
            &std::cell::RefCell<PerformedMembers>,
        )
            -> Result<WorthQueryOutputDemandAdvance, WorthQueryOutputDemandDenial>,
    ) -> Result<WorthQueryOutputDemandAdvance, WorthQueryOutputDemandDenial>
    where
        Family: WorthQueryProducerOutputFamily<Schema>,
    {
        let performed = std::cell::RefCell::new(PerformedMembers::start());
        let stop = match advance(demand, &performed) {
            Ok(progress) => {
                let basis = demand.observed_source.selected_product_commit();
                let occurrence = demand.observed_source.selected_product_occurrence();
                let caller_key = demand.interest.as_ref().map(|interest| interest.key());
                for performed_key in performed.borrow().performed_keys() {
                    if caller_key.is_none_or(|key| key != performed_key) {
                        self.retain_accepted_output(execution, performed_key, basis, occurrence)?;
                    }
                }
                if let Some(interest) = &demand.interest {
                    self.retain_accepted_output(execution, interest.key(), basis, occurrence)?;
                }
                demand.settled |= matches!(progress, WorthQueryOutputDemandAdvance::Settled(_));
                return Ok(progress);
            }
            Err(stop) => {
                let basis = demand.observed_source.selected_product_commit();
                let occurrence = demand.observed_source.selected_product_occurrence();
                if occurrence.is_some() {
                    for performed_key in performed.borrow().performed_keys() {
                        let _ = self.retain_accepted_output(
                            execution,
                            performed_key,
                            basis,
                            occurrence,
                        );
                    }
                }
                stop
            }
        };
        if stop.kind() == WorthQueryOutputDemandDenialKind::ProducerDomainDenied
            && let Some(source) = demand
                .interest
                .as_ref()
                .and_then(|interest| interest.durable_readmission())
        {
            source.retain_domain_failure(execution, &stop)?;
        }
        if stop.has_read_cleanup() {
            let diagnostic = stop.clone();
            demand.terminal_caller_denial = Some(stop);
            return Err(diagnostic);
        }
        if matches!(
            stop.kind(),
            WorthQueryOutputDemandDenialKind::ExecutionRequest(_)
        ) && stop.recovery_posture()
            == super::super::WorthQueryOutputDemandRecoveryPosture::Terminal
        {
            demand
                .terminal_caller_denial
                .get_or_insert_with(|| stop.clone());
        }
        Err(stop)
    }

    pub fn advance_output_demand_with_commit_authority<Family>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,

        demand: &mut WorthQueryAdmittedOutputDemand<Schema, Family>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request_scope: &WorthQueryRequestScope,
        delivery_branch: crate::basis::WorthQueryProductBranch,
        disclosure: crate::domain_computation::primary_graph::WorthQueryApplicationOutputDemandSource<
            FamilySourceQuery<Schema, Family>,
            FamilySourceValue<Schema, Family>,
        >,
        commit_authority: worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::WorthQueryProducerCommitAuthority,

        performed: &std::cell::RefCell<PerformedMembers>,
    ) -> Result<WorthQueryOutputDemandAdvance, WorthQueryOutputDemandDenial>
    where
        Family: WorthQueryProducerOutputFamily<Schema>,
        FamilySourceValue<Schema, Family>: 'static,
        FamilySourceQuery<Schema, Family>: 'static,
    {
        let mut disclosure = Some(disclosure);
        self.advance_output_demand_with_prepared_source(
            execution,
            phase,
            demand,
            principal,
            request_scope,
            delivery_branch,
            |_| Ok(disclosure.take()),
            commit_authority,
            performed,
        )
    }
}
