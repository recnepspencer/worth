use crate::equality_type_id::EqualityTypeId as TypeId;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use worth_query_installation::facade::{ApplicationSchema, WorthQueryInstalledApplicationSchema};

use crate::domain_computation::application_aftermath::WorthQueryExternalEffectTransport;
use crate::domain_computation::authorization::{
    WorthQueryInstalledAuthorizationRegistry, WorthQueryRuntimeClock,
};
use crate::domain_computation::execution_runtime::WorthQueryExecutionRuntime;
use crate::domain_computation::managed_run::WorthQueryRecoveryHandleRegistry;

use super::{
    WorthQueryPrimaryGraphInstallationDenial, WorthQueryPrimaryGraphInstallationDenialKind,
    WorthQueryPrimaryGraphPublication,
};
pub use crate::domain_computation::application_aftermath::WorthQueryInboundCleanupReport;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;

pub mod aftermath_state;
pub mod outputs_state;
mod runtime_custody;
mod secret_custody;
mod secret_reveal;
use secret_custody::HomeSecretCustody;
pub(crate) mod blob_authoring;

pub mod certification_controls;
pub mod certification_cost;
pub mod certification_managed_index;
pub mod durable_admission;
pub mod external_dispatch_attempt;
pub mod graph_participation;
pub mod home_retirement {
    pub mod participation;
    pub use participation::PrimaryGraphParticipationCustody;
}
pub mod home_retirement_denial;
pub mod inbound_occurrence;
pub mod inbound_publication;
pub mod mutation_partition;
pub mod observed;
pub mod operation_control;
pub mod operation_input_capture;
pub mod oracle_observation;
pub mod recovery_custody;
mod scoped_effect_authority;
pub mod teardown;

pub use certification_cost::{
    WorthQueryCertificationApplicationWork, WorthQueryCertificationCostObservation,
    WorthQueryCertificationCostRuntimeExt, WorthQueryCertificationCostScope,
    WorthQueryCertificationWorldHistory, WorthQueryCertificationWorldRetention,
};
pub use home_retirement_denial::{WorthQueryHomeRetirementDenial, WorthQueryHomeRetirementOwner};
pub use inbound_occurrence::{
    WorthQueryAdmittedInboundOccurrence, WorthQueryAuthenticatedInboundOccurrence,
    WorthQueryCorrelatedInboundOccurrence, WorthQueryInboundAdmissionDenial,
    WorthQueryInboundAuthenticatedPermanentDenial, WorthQueryInboundCostObservation,
    WorthQueryInboundMaintenanceReport, WorthQueryInboundPermanentDenialKind,
    WorthQueryInboundReceipt, WorthQueryInboundTerminalObservation,
    WorthQueryInboundVerifierHandle, WorthQueryInstalledTransportCompletionBinding,
};
pub use inbound_publication::{
    InstalledTransportCompletion, InstalledTransportResumeOutcome,
    PerformedInstalledTransportCompletion, WorthQueryInboundPublicationDenial,
    WorthQueryInboundPublicationOutcome, WorthQueryPerformedInboundCompletion,
    WorthQueryUnpublishedInboundCompletion,
};
pub use operation_control::{
    WorthQueryApplicationAttemptOperationControl, WorthQuerySourcePublicationHeadForTest,
    WorthQuerySourcePublicationImageForTest,
};
pub use oracle_observation::{
    WorthQueryOracleHistoryPageForTest, WorthQueryOracleOccurrenceForTest,
    WorthQueryOracleSignalMovementForTest,
};
pub use scoped_effect_authority::WorthQueryScopedEffectAuthority;

/// Concrete state fields owned by `WorthQueryPrimaryGraphApplicationRuntimeInner<Schema>`.
pub struct WorthQueryPrimaryGraphApplicationRuntimeFields<Schema> {
    pub installed_schema: WorthQueryInstalledApplicationSchema<Schema>,
    pub execution_owner: Option<WorthQueryExecutionRuntime>,
    pub application_readiness_schema_token: String,
    pub publication: WorthQueryPrimaryGraphPublication,
    pub checkpoint_restore_work: Option<worth_relational::facade::durability::CheckpointRestoreWork>,
    pub authorization: Arc<WorthQueryInstalledAuthorizationRegistry>,
    pub authorization_clock: Arc<WorthQueryRuntimeClock>,
    pub relational_branch_identity: worth_relational::facade::branch::RelationalBranchIdentity,
    pub bridge: super::managed_bridge::WorthQueryInstalledApplicationBridge,
    pub product_runtime: crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
    pub recovered_program_source_delivery: super::provider::recovered_program_source_delivery::RecoveredProgramSourceDeliveryRegistration,
    pub basis_leases: super::application_query::resource_lifecycle::WorthQueryApplicationBasisRegistry,
    pub granular_invalidation: super::WorthQueryGranularInvalidationInstallation,
    pub primary_provider: super::provider::PrimaryProviderCustody,
    pub graph_participation: Option<home_retirement::PrimaryGraphParticipationCustody>,
    pub observed_source_meanings: Option<super::application_query::observed_source::source_identity::WorthQueryObservedSourceMeaningRegistry>,
    pub aftermath: aftermath_state::ApplicationAftermathState,
    pub outputs: outputs_state::ApplicationOutputState,
    pub mutation_partitions: mutation_partition::ApplicationMutationPartitions,
    pub workflow_coverage: super::workflow::adoption::WorkflowVocabularyCoverageRegistry,
    pub installed_operations: Arc<worth_query_installation::facade::InstalledOperationCatalog>,
    pub post_conditional_teardown: teardown::ApplicationPostConditionalTeardown,
    pub mutation_handlers: super::handler::InstalledMutationHandlerRegistry<Schema>,
    pub mutation_projection:
        super::WorthQueryApplicationProjectionAuthority<Schema>,
    pub installed_producers:
        super::application_contribution::WorthQueryInstalledApplicationProducerRegistry<Schema>,
    pub output_teardown: teardown::ApplicationOutputTeardown,
    pub program_required_bindings: std::collections::HashSet<TypeId>,
    pub program_required_operations: std::collections::HashSet<TypeId>,
    pub workflow_guarded_operations: std::collections::HashSet<TypeId>,
    pub program_support:
        Option<super::program_occurrence::WorthQueryInstalledProgramSupport<Schema>>,
    pub signing_owners: std::sync::Mutex<
        std::collections::BTreeMap<
            worth_query_declaration::facade::application_program::ApplicationProgramRevision,
            worth_query_admission::facade::authentication_event::WorthQueryAuthenticationEventSigningOwner<Schema>,
        >,
    >,
    pub installed_conditionals:
        super::application_contribution::WorthQueryInstalledApplicationConditionalRegistry<Schema>,
    pub managed_indexes:
        super::application_query::managed_index::ManagedIndexProviderCatalog<Schema>,
    pub reviewed_query_work:
        super::application_query::reviewed_work_reuse::ReviewedQueryGraphWorkReuse,
    pub workflow_teardown: teardown::ApplicationWorkflowTeardown,
    #[doc(hidden)]
    pub conditional_admission_port:
        std::sync::Weak<dyn crate::ports::ConditionalDefinitionAdmissionPort>,
}

/// Installed domain handles owned by `WorthQueryPrimaryGraphApplicationRuntime<Schema>` after
/// its leading conditional-cleanup field.
pub struct WorthQueryPrimaryGraphApplicationRuntimeInner<Schema> {
    fields: Box<WorthQueryPrimaryGraphApplicationRuntimeFields<Schema>>,
    pub(crate) principal_read_reuse: super::resolution::principal_read_reuse::PrincipalReadReuse,
    pub(crate) global_principals: std::sync::OnceLock<super::resolution::GlobalPrincipalSource>,
    secrets: std::sync::OnceLock<HomeSecretCustody>,
    blob_authoring: std::sync::OnceLock<blob_authoring::HomeBlobAuthoring<Schema>>,
    /// The Home's judge of a scoped fork's authority at each contact.
    pub(crate) scoped_effect_authority:
        std::sync::OnceLock<WorthQueryScopedEffectAuthority<Schema>>,
}

impl<Schema: 'static> WorthQueryPrimaryGraphApplicationRuntimeInner<Schema> {
    pub fn new(fields: WorthQueryPrimaryGraphApplicationRuntimeFields<Schema>) -> Self {
        Self {
            fields: Box::new(fields),
            principal_read_reuse: Default::default(),
            global_principals: std::sync::OnceLock::new(),
            secrets: std::sync::OnceLock::new(),
            blob_authoring: std::sync::OnceLock::new(),
            scoped_effect_authority: std::sync::OnceLock::new(),
        }
    }
}

impl<Schema> std::ops::Deref for WorthQueryPrimaryGraphApplicationRuntimeInner<Schema> {
    type Target = WorthQueryPrimaryGraphApplicationRuntimeFields<Schema>;

    fn deref(&self) -> &Self::Target {
        &self.fields
    }
}

impl<Schema> std::ops::DerefMut for WorthQueryPrimaryGraphApplicationRuntimeInner<Schema> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.fields
    }
}

/// Crate-internal alias so all moved `impl WorthQueryPrimaryGraphApplicationRuntime<Schema>`
/// blocks compile directly against `WorthQueryPrimaryGraphApplicationRuntimeInner<Schema>`.
pub type WorthQueryPrimaryGraphApplicationRuntime<Schema> =
    WorthQueryPrimaryGraphApplicationRuntimeInner<Schema>;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntimeInner<Schema> {
    pub fn bind_global_principals(&self, source: super::resolution::GlobalPrincipalSource) {
        self.primary_provider
            .bind_blob_custody(source.world.clone());
        assert!(
            self.global_principals.set(source).is_ok(),
            "Home global principal source is already bound"
        );
    }

    pub fn uses_global_principal_source(
        &self,
        world: &Arc<worth_runtime_world::facade::GlobalRelationalWorld>,
    ) -> bool {
        self.global_principals
            .get()
            .is_some_and(|source| source.belongs_to(world))
    }

    pub fn operation_requires_application_program<Operation: 'static>(&self) -> bool {
        self.program_support.is_some()
            || self
                .program_required_operations
                .contains(&TypeId::of::<Operation>())
    }

    pub fn operation_requires_workflow_authority<Operation: 'static>(&self) -> bool {
        self.workflow_guarded_operations
            .contains(&TypeId::of::<Operation>())
    }

    pub fn requires_application_program<Binding>(&self) -> bool
    where
        Schema: worth_query_installation::facade::ApplicationSchema,
        Binding: worth_query_declaration::facade::application_operation::ApplicationMutationBinding<
            Schema,
        >,
    {
        self.program_support.is_some()
            || self
                .program_required_bindings
                .contains(&TypeId::of::<Binding>())
            || self
                .program_required_operations
                .contains(&TypeId::of::<Binding::Operation>())
    }

    pub fn is_branch_adoption_original(
        &self,
        effects: &worth_runtime_world::facade::WorldRecoveredUnpublishedEffects,
    ) -> Result<bool, super::query_obligations::QueryObligationDenial> {
        self.installed_program_support()
            .map(|support| support.lifecycle().is_adoption_original(effects))
            .transpose()
            .map(|adoption| adoption.unwrap_or(false))
    }

    pub fn installed_program_support(
        &self,
    ) -> Option<&super::program_occurrence::WorthQueryInstalledProgramSupport<Schema>> {
        self.program_support.as_ref()
    }

    #[inline]
    pub fn authentication_is_expired(&self, valid_until: std::time::Instant) -> bool {
        self.authorization_clock
            .admission_clock()
            .deadline_at(valid_until)
            .is_elapsed()
    }
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntimeInner<Schema>
where
    Schema: ApplicationSchema + 'static,
{
    pub fn producer<Binding>(&self) -> Option<Arc<Binding::Provider>>
    where
        Binding: super::application_contribution::WorthQueryApplicationProducerBinding<Schema>,
    {
        self.installed_producers.provider::<Binding>()
    }

    pub fn current_world(&self) -> crate::basis::WorthQueryProductBranch {
        self.product_runtime.root_product_branch()
    }

    pub fn installed_schema(&self) -> &WorthQueryInstalledApplicationSchema<Schema> {
        &self.installed_schema
    }

    #[inline]
    pub fn publication(&self) -> &WorthQueryPrimaryGraphPublication {
        &self.publication
    }

    #[inline]
    pub fn checkpoint_restore_work(
        &self,
    ) -> Option<worth_relational::facade::durability::CheckpointRestoreWork> {
        self.checkpoint_restore_work
    }

    #[inline]
    pub fn granular_invalidation_installation(
        &self,
    ) -> super::WorthQueryGranularInvalidationInstallation {
        self.granular_invalidation.current()
    }

    #[inline]
    pub fn application_query_basis_observer(
        &self,
    ) -> super::application_query::WorthQueryApplicationBasisObserver {
        self.basis_leases.observer()
    }

    #[inline]
    pub fn capability_plan_compilation_evidence(
        &self,
    ) -> crate::domain_computation::authorization::WorthQueryCapabilityPlanCompilationEvidence {
        self.authorization.capability_compilation()
    }

    #[doc(hidden)]
    #[inline]
    pub fn workflow_compilation_reuse_counters(
        &self,
    ) -> worth_query_execution_contracts::facade::WorthQueryWorkflowCompilationReuseCounters {
        self.retain_primary_graph_integration_handle()
            .expect("a published application retains its primary graph")
            .workflow_compilation_reuse_counters()
    }

    #[doc(hidden)]
    #[inline]
    pub fn workflow_instance_progress_counters(
        &self,
    ) -> worth_query_execution_contracts::facade::WorthQueryWorkflowInstanceProgressCounters {
        self.retain_primary_graph_integration_handle()
            .expect("a published application retains its primary graph")
            .workflow_instance_progress_counters()
    }

    #[inline]
    pub fn graph_work_resource_support(
        &self,
    ) -> worth_query_admission::facade::resource_admission::WorthQueryExecutionResourceSupportSnapshot
    {
        self.primary_provider.application_resource_support()
    }

    #[inline]
    pub fn graph_work_resource_support_ref(
        &self,
    ) -> &worth_query_admission::facade::resource_admission::WorthQueryExecutionResourceSupportSnapshot
{
        self.primary_provider.application_resource_support_ref()
    }

    #[inline]
    pub fn graph_work_provider_identity(&self) -> &std::sync::Arc<str> {
        self.graph_participation().provider_identity()
    }

    #[inline]
    pub fn close_live_delivery(&self) -> WorthQueryApplicationLiveDeliveryCloseReceipt {
        WorthQueryApplicationLiveDeliveryCloseReceipt {
            remaining_live_consumers: self.primary_provider.live_delivery_ref().close(),
        }
    }
}

/// Receipt from closing this runtime's live delivery.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationLiveDeliveryCloseReceipt {
    pub(crate) remaining_live_consumers: usize,
}

impl WorthQueryApplicationLiveDeliveryCloseReceipt {
    pub const fn remaining_live_consumers(self) -> usize {
        self.remaining_live_consumers
    }

    pub const fn owner_terminal(self) -> bool {
        self.remaining_live_consumers == 0
    }
}

mod runtime_diagnostics;
pub use runtime_diagnostics::WorthQuerySignalRuntimeDiagnosticsDenial;

mod reachability_closures;
pub use reachability_closures::WorthQueryReachabilityClosureState;

mod retained_storage;
pub use retained_storage::{
    WorthQueryRetainedStorageDiagnostics, WorthQueryRetainedStorageDiagnosticsDenial,
};
