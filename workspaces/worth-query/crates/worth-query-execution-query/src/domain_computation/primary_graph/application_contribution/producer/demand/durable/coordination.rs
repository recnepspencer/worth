use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::facade::product::WorthQueryProductBranch;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;

impl<S: ApplicationSchema + 'static> WorthQueryPrimaryGraphApplicationRuntime<S> {
    /// Recover the retained original source; query admission uses fresh authority.
    /// The descriptor is checked against this Home's actual pending obligation.
    pub fn readmit_original_output_demand<F>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        request: &WorthQueryRequestScope,
        branch: WorthQueryProductBranch,
        original: &WorthQueryOriginalOutputDemand,
    ) -> Result<WorthQueryAdmittedOutputDemand<S, F>, WorthQueryOutputDemandDenial>
    where
        F: WorthQueryProducerOutputFamily<S>,
        FamilySourceValue<S, F>:
            crate::domain_computation::primary_graph::WorthQueryApplicationProjection<
                    S,
                    FamilySourceQuery<S, F>,
                > + 'static,
        FamilySourceQuery<S, F>: 'static,
    {
        let execution = phase
            .checked_execution_request_for(self.product_runtime())
            .map_err(|cause| {
                WorthQueryOutputDemandDenial::new(
                    WorthQueryOutputDemandDenialKind::ExecutionRequest(cause),
                    F::IDENTITY,
                )
            })?;
        let history = self
            .installed_program_support()
            .ok_or_else(unavailable)?
            .obligation_history();
        if !history.output_demand_retained(original.position) {
            return Err(unavailable());
        }
        let row = history
            .output_demand(original.position)
            .ok_or_else(unavailable)?;
        if row.basis != original.basis || row.family != F::IDENTITY {
            return Err(unavailable());
        }
        let selected = self
            .on_branch(branch)
            .select(phase)
            .map_err(|cause| WorthQueryOutputDemandDenial::product_selection(cause, F::IDENTITY))?;
        if selected.product().branch_identity().name().as_str() != row.branch {
            return Err(unavailable());
        }
        drop(selected);
        let binding = self
            .installed_schema
            .installed_query_binding::<F::Source>()
            .map_err(|_| unavailable())?;
        let (source, retained) = super::super::super::execution::recorded_demand::readmit_source::<
            S,
            F,
        >(&binding, &execution, self, principal, request, &row)?;
        let demand = self.admit_dependent_output_demand::<F>(
            &execution,
            source,
            self.output_demand_resource_profile().limits(),
            retained,
        )?;
        demand.adopt_recorded_membership(self, &row)?;
        Ok(demand)
    }
}
