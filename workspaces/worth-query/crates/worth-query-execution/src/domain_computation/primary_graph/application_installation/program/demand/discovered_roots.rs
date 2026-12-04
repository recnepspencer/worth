use crate::equality_type_id::EqualityTypeId as TypeId;
use worth_query_declaration::facade::application_program::{
    ApplicationConnectionShape, ApplicationOutputGraphShape, ApplicationProgramDefinition,
};
use worth_query_declaration::facade::application_query::ApplicationQueryBinding;
use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationStructuredValueBinding,
};
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal;
use worth_query_execution_lineage::facade::ports::PreparedRequiredOutputSourceInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;

use super::{WorthQueryAdmittedProgramOutput, WorthQueryProgramApplicationRuntime};
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationDiscoveredOutputConnection, WorthQueryApplicationOutputDemand,
    WorthQueryApplicationOutputDemandSource, WorthQueryOutputDemandDenial,
    WorthQueryOutputDemandDenialKind, WorthQueryPreparedRequiredOutputSource,
    WorthQueryProducerOutputFamily,
};

type RootConnection<Schema, Root> =
    <<Root as ApplicationOutputGraphShape<Schema>>::RootConnection as ApplicationConnectionShape<
        Schema,
    >>::Binding;
pub type WorthQueryDiscoveredProgramRootDemand<Schema, Root> =
    <RootConnection<Schema, Root> as WorthQueryApplicationDiscoveredOutputConnection<Schema>>::Demand;
type Family<Schema, Root> =
    <WorthQueryDiscoveredProgramRootDemand<Schema, Root> as WorthQueryApplicationOutputDemand<
        Schema,
    >>::OutputFamily;
type Source<Schema, Root> =
    <Family<Schema, Root> as WorthQueryProducerOutputFamily<Schema>>::Source;
type SourceQuery<Schema, Root> = <Source<Schema, Root> as ApplicationQueryBinding<Schema>>::Query;
type SourceValue<Schema, Root> =
    <<Source<Schema, Root> as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value;

impl<Schema, Program> WorthQueryProgramApplicationRuntime<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema>,
{
    /// Checks retained discovered-source custody before a detached continuation
    /// reads or mutates any program state. This validates existing authority;
    /// it neither duplicates the prepared token nor recovers roots from a receipt.
    pub fn validate_discovered_program_source<Root>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        prepared: &WorthQueryPreparedRequiredOutputSource,
        receipt: &crate::domain_computation::primary_graph::WorthQueryOutputSourceEvidence,
        observation: &crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation,
        principal: &worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        branch: crate::basis::WorthQueryProductBranch,
    ) -> Result<(), WorthQueryOutputDemandDenial>
    where
        Root: ApplicationOutputGraphShape<Schema>
            + worth_query_declaration::facade::application_program::ApplicationDiscoveredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationDiscoveredOutputConnection<Schema>,
    {
        let phase_request = match execution_request_for(phase, self.backing.runtime().inner.runtime.product_runtime_ref()) {
            Ok(request) => request,
            Err(cause) => return Err(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial::new(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()), "program-source-phase")),
        };
        let execution = &phase_request;

        self.require_discovered_root::<Root>()?;
        if prepared.runtime_authority()
            != self
                .backing
                .runtime()
                .inner
                .runtime
                .authority_identity()
                .as_u64()
            || prepared.source_commit() != receipt.source_commit()
            || prepared.source_commit() != observation.selected_commit()
            || prepared.product_occurrence() != observation.branch_incarnation()
            || branch.occurrence() != observation.branch_incarnation()
        {
            return Err(WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::ForeignSource,
                "discovered continuation differs from its original runtime or publication",
            ));
        }
        self.backing.runtime().inner.runtime.output_demands_ref().validate_recovery_root_kind(
            receipt,
            crate::domain_computation::primary_graph::application_output_demand::PreparedOutputRootKind::Discovered(TypeId::of::<Root>()),
        )?;
        self.backing
            .runtime()
            .select_application_read_observation_with_request(execution, observation)
            .map_err(|denial| {
                WorthQueryOutputDemandDenial::product_selection(
                    denial,
                    "discovered continuation observation",
                )
            })?;
        use worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption;
        let kind = match request.interruption() {
            Some(WorthQueryRequestInterruption::Cancelled) => {
                Some(WorthQueryOutputDemandDenialKind::Cancelled)
            }
            Some(WorthQueryRequestInterruption::DeadlineExceeded) => {
                Some(WorthQueryOutputDemandDenialKind::TimedOut)
            }
            None if self
                .backing
                .runtime()
                .authentication_is_expired(principal.valid_until()) =>
            {
                Some(WorthQueryOutputDemandDenialKind::SourcePrincipal(
                    PrincipalRefusal::ExpiredAuthentication,
                ))
            }
            None => None,
        };
        match kind {
            Some(kind) => Err(WorthQueryOutputDemandDenial::new(
                kind,
                "discovered continuation request",
            )),
            None => Ok(()),
        }
    }

    pub fn retain_discovered_program_source<Root>(
        &self,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        prepared: &WorthQueryPreparedRequiredOutputSource,
    ) -> Result<WorthQueryPreparedRequiredOutputSource, WorthQueryOutputDemandDenial>
    where
        Root: ApplicationOutputGraphShape<Schema>
            + worth_query_declaration::facade::application_program::ApplicationDiscoveredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationDiscoveredOutputConnection<Schema>,
    {
        self.require_discovered_root::<Root>()?;
        if prepared.runtime_authority()
            != self
                .backing
                .runtime()
                .inner
                .runtime
                .authority_identity()
                .as_u64()
        {
            return Err(WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::ForeignSource,
                "the program source belongs to another runtime",
            ));
        }
        self.backing.runtime().inner.runtime.output_demands_ref().retain_program_source(
            prepared,
            crate::domain_computation::primary_graph::application_output_demand::PreparedOutputRootKind::Discovered(TypeId::of::<Root>()),
        )
    }

    pub fn validate_recovered_discovered_program_root_currentness<Root>(
        &self,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        prepared: &WorthQueryPreparedRequiredOutputSource,
        retained: &WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, Root>,
            SourceValue<Schema, Root>,
        >,
        current: &WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, Root>,
            SourceValue<Schema, Root>,
        >,
    ) -> Result<(), WorthQueryOutputDemandDenial>
    where
        Root: ApplicationOutputGraphShape<Schema>
            + worth_query_declaration::facade::application_program::ApplicationDiscoveredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationDiscoveredOutputConnection<Schema>,
    {
        self.require_discovered_root::<Root>()?;
        self.backing
            .runtime()
            .inner
            .validate_recovered_output_source_currentness(prepared, retained, current)
    }

    pub fn bind_prepared_discovered_program_root_sources<Root>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        prepared: &WorthQueryPreparedRequiredOutputSource,
        sources: &[WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, Root>,
            SourceValue<Schema, Root>,
        >],
    ) -> Result<(), WorthQueryOutputDemandDenial>
    where
        Root: ApplicationOutputGraphShape<Schema>
            + worth_query_declaration::facade::application_program::ApplicationDiscoveredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationDiscoveredOutputConnection<Schema>,
    {
        self.require_discovered_root::<Root>()?;
        self.backing
            .runtime()
            .inner
            .bind_prepared_output_sources(phase, prepared, sources)
    }

    pub fn admit_performed_discovered_program_root_output<Root>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        source: WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, Root>,
            SourceValue<Schema, Root>,
        >,
        limits: crate::domain_computation::execution_runtime::WorthQueryOutputDemandLimits,
        prepared: &WorthQueryPreparedRequiredOutputSource,
        retained_program_basis: std::sync::Arc<
            crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation,
        >,
    ) -> Result<
        WorthQueryAdmittedProgramOutput<
            Schema,
            Program,
            WorthQueryDiscoveredProgramRootDemand<Schema, Root>,
        >,
        WorthQueryOutputDemandDenial,
    >
    where
        Root: ApplicationOutputGraphShape<Schema>
            + worth_query_declaration::facade::application_program::ApplicationDiscoveredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationDiscoveredOutputConnection<Schema>,
    {
        let phase_request = match execution_request_for(phase, self.backing.runtime().inner.runtime.product_runtime_ref()) {
            Ok(request) => request,
            Err(cause) => return Err(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial::new(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()), "output-demand-phase")),
        };
        let execution = &phase_request;

        self.require_discovered_root::<Root>()?;
        let artifact = self.validate_derived_artifact_demand::<
            <Root as ApplicationOutputGraphShape<Schema>>::RootConnection,
            WorthQueryDiscoveredProgramRootDemand<Schema, Root>,
        >()?;
        let limits = self
            .backing
            .runtime()
            .output_demand_resource_profile()
            .constrain(limits);
        self.backing.runtime()
            .admit_performed_output_demand::<Family<Schema, Root>>(execution,
                source,
                limits,
                prepared,
                retained_program_basis,
            )
            .map(|admitted| WorthQueryAdmittedProgramOutput {
                admitted,
                original_result: super::original_result::OriginalProgramResult::Awaiting,
                original_root_completion: None,
                target_feature: TypeId::of::<<<Root as ApplicationOutputGraphShape<Schema>>::RootConnection as ApplicationConnectionShape<Schema>>::TargetFeature>(),
                artifact,
                marker: std::marker::PhantomData,
            })
    }

    pub fn recover_discovered_program_root_output<Root>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        source: WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, Root>,
            SourceValue<Schema, Root>,
        >,
        current: WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, Root>,
            SourceValue<Schema, Root>,
        >,
        limits: crate::domain_computation::execution_runtime::WorthQueryOutputDemandLimits,
        source_receipt: &crate::domain_computation::primary_graph::WorthQueryOutputSourceEvidence,
    ) -> Result<
        WorthQueryAdmittedProgramOutput<
            Schema,
            Program,
            WorthQueryDiscoveredProgramRootDemand<Schema, Root>,
        >,
        WorthQueryOutputDemandDenial,
    >
    where
        Root: ApplicationOutputGraphShape<Schema>
            + worth_query_declaration::facade::application_program::ApplicationDiscoveredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationDiscoveredOutputConnection<Schema>,
    {
        let phase_request = match execution_request_for(phase, self.backing.runtime().inner.runtime.product_runtime_ref()) {
            Ok(request) => request,
            Err(cause) => return Err(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial::new(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()), "output-demand-phase")),
        };
        let execution = &phase_request;

        self.require_discovered_root::<Root>()?;
        let artifact = self.validate_derived_artifact_demand::<
            <Root as ApplicationOutputGraphShape<Schema>>::RootConnection,
            WorthQueryDiscoveredProgramRootDemand<Schema, Root>,
        >()?;
        let limits = self
            .backing
            .runtime()
            .output_demand_resource_profile()
            .constrain(limits);
        self.backing.runtime().inner.validate_recovered_output_root_kind(
            source_receipt,
            crate::domain_computation::primary_graph::application_output_demand::PreparedOutputRootKind::Discovered(TypeId::of::<Root>()),
        )?;
        self.backing.runtime()
            .inner.admit_recovered_output_demand::<Family<Schema, Root>>(execution,
                source,
                current,
                limits,
                source_receipt,
            )
            .map(|admitted| WorthQueryAdmittedProgramOutput {
                admitted,
                original_result: super::original_result::OriginalProgramResult::Awaiting,
                original_root_completion: None,
                target_feature: TypeId::of::<<<Root as ApplicationOutputGraphShape<Schema>>::RootConnection as ApplicationConnectionShape<Schema>>::TargetFeature>(),
                artifact,
                marker: std::marker::PhantomData,
            })
    }

    fn require_discovered_root<Root>(&self) -> Result<(), WorthQueryOutputDemandDenial>
    where
        Root: ApplicationOutputGraphShape<Schema>
            + worth_query_declaration::facade::application_program::ApplicationDiscoveredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationDiscoveredOutputConnection<Schema>,
    {
        if self.contains_output_root::<Root>() {
            Ok(())
        } else {
            Err(WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::ForeignDemand,
                "selected discovered output root is not installed for this program",
            ))
        }
    }
}
