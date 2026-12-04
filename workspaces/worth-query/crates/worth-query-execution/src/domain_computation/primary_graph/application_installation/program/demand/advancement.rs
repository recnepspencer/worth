use super::*;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

impl<Schema, Program> WorthQueryProgramApplicationRuntime<Schema, Program>
where
    Schema: ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
{
    pub fn advance_program_output<Demand>(
        &self,

        phase: &WorthQueryAdvancementPhase<'_>,

        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        demand: &mut WorthQueryAdmittedProgramOutput<Schema, Program, Demand>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request_scope: &WorthQueryRequestScope,
        delivery_branch: crate::basis::WorthQueryProductBranch,
        disclosure: WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, Demand>,
            SourceValue<Schema, Demand>,
        >,
    ) -> Result<WorthQueryProgramOutputAdvance<Schema, Program, Demand>, WorthQueryOutputDemandDenial>
    where
        Demand: WorthQueryApplicationOutputDemand<Schema>,
        SourceValue<Schema, Demand>: 'static,
        SourceQuery<Schema, Demand>: 'static,
    {
        let phase_request = match execution_request_for(phase, self.backing.runtime().inner.runtime.product_runtime_ref()) {
            Ok(request) => request,
            Err(cause) => return Err(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial::new(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()), "output-demand-phase")),
        };
        let execution = &phase_request;

        let progress = self
            .backing
            .runtime()
            .inner
            .advance_program_output_demand(
                execution,
                phase,
                &mut demand.admitted,
                principal,
                request_scope,
                delivery_branch,
                disclosure,
            )
            .map_err(|mut denial| {
                if let Some(cleanup) = demand.admitted.take_read_cleanup() {
                    denial = denial.with_read_cleanup(cleanup);
                }
                denial
            })?;
        if matches!(progress, WorthQueryOutputDemandAdvance::Progressed) {
            demand.retain_original_result(execution, self.backing.runtime())?;
        }
        Ok(match progress {
            WorthQueryOutputDemandAdvance::Pending => WorthQueryProgramOutputAdvance::Pending,
            WorthQueryOutputDemandAdvance::Progressed => WorthQueryProgramOutputAdvance::Progressed,
            WorthQueryOutputDemandAdvance::Settled(retained) => {
                if let Some(completion) = &demand.original_root_completion {
                    completion.completed(&retained);
                }
                WorthQueryProgramOutputAdvance::Settled(WorthQuerySettledProgramOutput {
                    retained,
                    target_feature: demand.target_feature,
                    artifact: demand.artifact,
                    marker: std::marker::PhantomData,
                })
            }
        })
    }
}
