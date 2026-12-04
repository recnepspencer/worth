use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

mod advancement;
mod source_recovery;
use crate::equality_type_id::EqualityTypeId as TypeId;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_program::{
    ApplicationConnectionShape, ApplicationOutputGraphShape, ApplicationProgramDefinition,
};
use worth_query_declaration::facade::application_query::ApplicationQueryBinding;
use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationStructuredValueBinding,
};
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

use super::WorthQueryProgramApplicationRuntime;
mod dependent;
mod discovered_roots;
mod fulfillment;
mod handle;
mod original_result;
mod read_close;
mod root_completion;
pub(in crate::domain_computation::primary_graph) use root_completion::OriginalProgramRootCompletion;
mod required_affinity;
pub(crate) mod unavailable;
use crate::domain_computation::primary_graph::{
    WorthQueryAdmittedOutputDemand, WorthQueryApplicationDependentOutputConnection,
    WorthQueryApplicationOutputDemand, WorthQueryApplicationOutputDemandSource,
    WorthQueryApplicationRequiredOutputConnection, WorthQueryOutputDemandAdvance,
    WorthQueryOutputDemandDenial, WorthQueryOutputDemandNotifications,
    WorthQueryOutputDemandSettlement, WorthQueryPreparedRequiredOutputSource,
    WorthQueryProducerOutputFamily,
};

type Family<Schema, Demand> = <Demand as WorthQueryApplicationOutputDemand<Schema>>::OutputFamily;
type Source<Schema, Demand> =
    <Family<Schema, Demand> as WorthQueryProducerOutputFamily<Schema>>::Source;
type SourceQuery<Schema, Demand> =
    <Source<Schema, Demand> as ApplicationQueryBinding<Schema>>::Query;
type SourceValue<Schema, Demand> =
    <<Source<Schema, Demand> as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
type RootConnectionRef<Schema, Root> =
    <Root as ApplicationOutputGraphShape<Schema>>::RootConnection;
type RootConnection<Schema, Root> =
    <RootConnectionRef<Schema, Root> as ApplicationConnectionShape<Schema>>::Binding;
pub type WorthQueryProgramRootDemand<Schema, Root> =
    <RootConnection<Schema, Root> as WorthQueryApplicationRequiredOutputConnection<Schema>>::Demand;
type ConnectionBinding<Schema, Connection> =
    <Connection as ApplicationConnectionShape<Schema>>::Binding;
type ConnectionDemand<Schema, Connection> =
    <ConnectionBinding<Schema, Connection> as WorthQueryApplicationDependentOutputConnection<
        Schema,
    >>::Demand;
type Artifact =
    worth_query_declaration::facade::application_program::ApplicationDerivedArtifactDeclaration;

/// Program-affine admission for one required output at any graph depth.
pub struct WorthQueryAdmittedProgramOutput<Schema, Program, Demand>
where
    Schema: ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
    Demand: WorthQueryApplicationOutputDemand<Schema>,
{
    admitted: WorthQueryAdmittedOutputDemand<Schema, Family<Schema, Demand>>,
    original_result: original_result::OriginalProgramResult<SourceQuery<Schema, Demand>>,
    pub(in crate::domain_computation::primary_graph) original_root_completion:
        Option<std::sync::Arc<OriginalProgramRootCompletion>>,
    target_feature: TypeId,
    artifact: Option<Artifact>,
    marker: std::marker::PhantomData<fn() -> Program>,
}

/// Settled output that authorizes admission of its declared child edges.
pub struct WorthQuerySettledProgramOutput<Schema, Program, Demand>
where
    Schema: ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
    Demand: WorthQueryApplicationOutputDemand<Schema>,
{
    retained: std::sync::Arc<WorthQueryOutputDemandSettlement>,
    target_feature: TypeId,
    artifact: Option<Artifact>,
    marker: std::marker::PhantomData<fn() -> (Schema, Program, Demand)>,
}

pub enum WorthQueryProgramOutputAdvance<Schema, Program, Demand>
where
    Schema: ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
    Demand: WorthQueryApplicationOutputDemand<Schema>,
{
    Pending,
    Progressed,
    Settled(WorthQuerySettledProgramOutput<Schema, Program, Demand>),
}

impl<Schema, Program> WorthQueryProgramApplicationRuntime<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema>,
{
    pub fn admit_program_root_output<Root>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        access: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        source: WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
            SourceValue<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
        >,
        limits: crate::domain_computation::execution_runtime::WorthQueryOutputDemandLimits,
    ) -> Result<
        WorthQueryAdmittedProgramOutput<Schema, Program, WorthQueryProgramRootDemand<Schema, Root>>,
        WorthQueryOutputDemandDenial,
    >
    where
        Root: ApplicationOutputGraphShape<Schema>
            + worth_query_declaration::facade::application_program::ApplicationFixedOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationRequiredOutputConnection<Schema>,
    {
        let phase_request = match execution_request_for(phase, self.backing.runtime().inner.runtime.product_runtime_ref()) {
            Ok(request) => request,
            Err(cause) => return Err(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial::new(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()), "output-demand-phase")),
        };
        let execution = &phase_request;

        if !self.contains_output_root::<Root>() {
            return Err(WorthQueryOutputDemandDenial::new(
                crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ForeignDemand,
                "selected output root is not installed for this program",
            ));
        }
        self.validate_program_root_artifact_source::<Root,
            <RootConnection<Schema, Root> as WorthQueryApplicationRequiredOutputConnection<Schema>>::Source,
        >(access)?;
        let artifact = self.validate_root_artifact_demand::<Root>()?;
        let limits = self
            .backing
            .runtime()
            .output_demand_resource_profile()
            .constrain(limits);
        self.backing.runtime()
            .inner.admit_required_output_demand::<
                Family<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
            >(execution, source, limits)
            .map(|admitted| WorthQueryAdmittedProgramOutput {
                admitted,
                original_result: original_result::OriginalProgramResult::Awaiting,
                original_root_completion: None,
                target_feature: TypeId::of::<
                    <RootConnectionRef<Schema, Root> as ApplicationConnectionShape<Schema>>::TargetFeature,
                >(),
                artifact,
                marker: std::marker::PhantomData,
            })
    }

    pub fn ensure_recovered_program_root_source_bound<Root>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        prepared: &WorthQueryPreparedRequiredOutputSource,
        source: &WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
            SourceValue<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
        >,
    ) -> Result<(), WorthQueryOutputDemandDenial>
    where
        Root: ApplicationOutputGraphShape<Schema>
            + worth_query_declaration::facade::application_program::ApplicationRequiredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationRequiredOutputConnection<Schema>,
    {
        if !self.contains_output_root::<Root>() {
            return Err(WorthQueryOutputDemandDenial::new(
                crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ForeignDemand,
                "selected output root is not installed for this program",
            ));
        }
        self.backing
            .runtime()
            .inner
            .ensure_recovered_output_source_bound(phase, prepared, source)
    }

    pub fn validate_recovered_program_root_currentness<Root>(
        &self,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        prepared: &WorthQueryPreparedRequiredOutputSource,
        retained: &WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
            SourceValue<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
        >,
        current: &WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
            SourceValue<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
        >,
    ) -> Result<(), WorthQueryOutputDemandDenial>
    where
        Root: ApplicationOutputGraphShape<Schema>
            + worth_query_declaration::facade::application_program::ApplicationRequiredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationRequiredOutputConnection<Schema>,
    {
        if !self.contains_output_root::<Root>() {
            return Err(WorthQueryOutputDemandDenial::new(
                crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ForeignDemand,
                "selected output root is not installed for this program",
            ));
        }
        self.backing
            .runtime()
            .inner
            .validate_recovered_output_source_currentness(prepared, retained, current)
    }

    pub fn bind_prepared_program_root_source<Root>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        prepared: &WorthQueryPreparedRequiredOutputSource,
        source: &WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
            SourceValue<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
        >,
    ) -> Result<(), WorthQueryOutputDemandDenial>
    where
        Root: ApplicationOutputGraphShape<Schema>
            + worth_query_declaration::facade::application_program::ApplicationRequiredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationRequiredOutputConnection<Schema>,
    {
        if !self.contains_output_root::<Root>() {
            return Err(WorthQueryOutputDemandDenial::new(
                crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ForeignDemand,
                "selected output root is not installed for this program",
            ));
        }
        self.backing
            .runtime()
            .inner
            .bind_prepared_output_source(phase, prepared, source)
    }

    pub fn recover_program_root_output<Root>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        source: WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
            SourceValue<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
        >,
        current: WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
            SourceValue<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
        >,
        limits: crate::domain_computation::execution_runtime::WorthQueryOutputDemandLimits,
        source_receipt: &crate::domain_computation::primary_graph::WorthQueryOutputSourceEvidence,
    ) -> Result<
        WorthQueryAdmittedProgramOutput<Schema, Program, WorthQueryProgramRootDemand<Schema, Root>>,
        WorthQueryOutputDemandDenial,
    >
    where
        Root: ApplicationOutputGraphShape<Schema>
            + worth_query_declaration::facade::application_program::ApplicationRequiredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationRequiredOutputConnection<Schema>,
    {
        let phase_request = match execution_request_for(phase, self.backing.runtime().inner.runtime.product_runtime_ref()) {
            Ok(request) => request,
            Err(cause) => return Err(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial::new(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()), "output-demand-phase")),
        };
        let execution = &phase_request;

        if !self.contains_output_root::<Root>() {
            return Err(WorthQueryOutputDemandDenial::new(
                crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ForeignDemand,
                "selected output root is not installed for this program",
            ));
        }
        let artifact = self.validate_root_artifact_demand::<Root>()?;
        let limits = self
            .backing
            .runtime()
            .output_demand_resource_profile()
            .constrain(limits);
        self.backing.runtime().inner.validate_recovered_output_root_kind(
            source_receipt,
            crate::domain_computation::primary_graph::application_output_demand::PreparedOutputRootKind::Required(TypeId::of::<Root>()),
        )?;
        self.backing.runtime()
            .inner.admit_recovered_output_demand::<
                Family<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
            >(execution,
                source,
                current,
                limits,
                source_receipt,
            )
            .map(|admitted| WorthQueryAdmittedProgramOutput {
                admitted,
                original_result: original_result::OriginalProgramResult::Awaiting,
                original_root_completion: None,
                target_feature: TypeId::of::<<RootConnectionRef<Schema, Root> as ApplicationConnectionShape<Schema>>::TargetFeature>(),
                artifact,
                marker: std::marker::PhantomData,
            })
    }

    pub fn admit_performed_program_root_output<Root>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        _: &crate::publication_boundary::WorthQueryProgramPublicationAccess,
        source: WorthQueryApplicationOutputDemandSource<
            SourceQuery<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
            SourceValue<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
        >,
        limits: crate::domain_computation::execution_runtime::WorthQueryOutputDemandLimits,
        prepared: &WorthQueryPreparedRequiredOutputSource,
        retained_program_basis: std::sync::Arc<
            crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation,
        >,
    ) -> Result<
        WorthQueryAdmittedProgramOutput<Schema, Program, WorthQueryProgramRootDemand<Schema, Root>>,
        WorthQueryOutputDemandDenial,
    >
    where
        Root: ApplicationOutputGraphShape<Schema>
            + worth_query_declaration::facade::application_program::ApplicationRequiredOutputRoot,
        RootConnection<Schema, Root>: WorthQueryApplicationRequiredOutputConnection<Schema>,
    {
        let phase_request = match execution_request_for(phase, self.backing.runtime().inner.runtime.product_runtime_ref()) {
            Ok(request) => request,
            Err(cause) => return Err(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial::new(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()), "output-demand-phase")),
        };
        let execution = &phase_request;

        if !self.contains_output_root::<Root>() {
            return Err(WorthQueryOutputDemandDenial::new(
                crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ForeignDemand,
                "selected output root is not installed for this program",
            ));
        }
        let artifact = self.validate_root_artifact_demand::<Root>()?;
        let limits = self
            .backing
            .runtime()
            .output_demand_resource_profile()
            .constrain(limits);
        self.backing.runtime()
            .admit_performed_output_demand::<
                Family<Schema, WorthQueryProgramRootDemand<Schema, Root>>,
            >(execution, source, limits, prepared, retained_program_basis)
            .map(|admitted| WorthQueryAdmittedProgramOutput {
                admitted,
                original_result: original_result::OriginalProgramResult::Awaiting,
                original_root_completion: None,
                target_feature: TypeId::of::<<RootConnectionRef<Schema, Root> as ApplicationConnectionShape<Schema>>::TargetFeature>(),
                artifact,
                marker: std::marker::PhantomData,
            })
    }
}

impl<Schema, Program> WorthQueryProgramApplicationRuntime<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema>,
{
}
