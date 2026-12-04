//! Native negative completion of a fixed leaf root, never a partial output tree.
use super::*;
use crate::equality_type_id::EqualityTypeId as TypeId;
use worth_query_declaration::facade::application_program::{
    ApplicationOutputLeaf, ApplicationRequiredOutputRoot,
};
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

impl<Schema: ApplicationSchema + 'static, Program: ApplicationProgramDefinition<Schema>>
    WorthQueryProgramApplicationRuntime<Schema, Program>
{
    /// Certifies the original failed root and releases only its source lifecycle.
    /// No successful output or publication is created by this operation.
    pub fn finish_unavailable_program_output<Root>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        demand: &mut WorthQueryAdmittedProgramOutput<
            Schema,
            Program,
            WorthQueryProgramRootDemand<Schema, Root>,
        >,
        prepared: &WorthQueryPreparedRequiredOutputSource,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        scope: &WorthQueryRequestScope,
        branch: crate::basis::WorthQueryProductBranch,
        disclosure: WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
            SourceValue<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
        >,
    ) -> Result<WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenial>
    where
        Root: ApplicationOutputGraphShape<Schema, Dependents = ApplicationOutputLeaf>
            + ApplicationRequiredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationRequiredOutputConnection<Schema>,
    {
        let phase_request = admit_unavailable_completion(
            phase,
            &self.backing.runtime().inner.runtime.product_runtime_ref(),
            || {
                self.contains_output_root::<Root>()
                    && demand.target_feature
                        == TypeId::of::<
                            <RootConnectionRef<Schema, Root> as ApplicationConnectionShape<
                                Schema,
                            >>::TargetFeature,
                        >()
            },
        )?;
        let execution = &phase_request;
        self.backing.runtime().inner.runtime.output_demands_ref().validate_owned_root_kind(prepared,
            crate::domain_computation::primary_graph::application_output_demand::PreparedOutputRootKind::Required(TypeId::of::<Root>()))?;
        self.backing
            .runtime()
            .inner
            .finish_unavailable_output_demand(
                execution,
                phase,
                &mut demand.admitted,
                prepared,
                principal,
                scope,
                branch,
                disclosure,
            )
    }
}

/// Phase custody precedes the installed root's demand-affinity admission.
pub fn admit_unavailable_completion<'scope>(
    phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<
        'scope,
    >,
    runtime: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
    owns_demand: impl FnOnce() -> bool,
) -> Result<worth_execution::ExecutionRequest<'scope, 'scope>, WorthQueryOutputDemandDenial> {
    let request = execution_request_for(phase, runtime)
        .map_err(|cause| {
        WorthQueryOutputDemandDenial::new(
            crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()),
            "program-source-phase",
        )
    })?;
    if !owns_demand() {
        return Err(WorthQueryOutputDemandDenial::new(
            crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ForeignDemand,
            "unavailable completion differs from the installed root",
        ));
    }
    Ok(request)
}
