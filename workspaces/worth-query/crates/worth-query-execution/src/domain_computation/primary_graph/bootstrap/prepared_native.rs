//! Exclusive installation custody ends before the operational source is shared.
use super::*;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;
use worth_relational::facade::runtime::RelationalInitialSchemaInstallationReceipt;

pub(in crate::domain_computation::primary_graph) struct PreparedNativeGraph {
    pub(super) native: RelationalRuntime,
    pub(in crate::domain_computation::primary_graph) layout: Arc<WorthQueryPrimaryGraphLayout>,
    managed_views: Arc<super::super::application_query::derived_view::ManagedDerivedViewRegistry>,
    binding: ApplicationSchemaBindingIdentity,
    pub(in crate::domain_computation::primary_graph) application_publication:
        Option<Arc<super::super::root::application_publication::ApplicationPublication>>,
}

impl PreparedNativeGraph {
    pub(super) fn new(
        native: RelationalRuntime,
        mut layout: WorthQueryPrimaryGraphLayout,
        binding: ApplicationSchemaBindingIdentity,
        managed_views: Arc<
            super::super::application_query::derived_view::ManagedDerivedViewRegistry,
        >,
        recovered: bool,
    ) -> Result<Self, WorthQueryPrimaryGraphInstallationDenial> {
        use super::super::root::index_installation::{
            register_primary_graph_indexes, IndexInstallationPosture,
        };
        let posture = if recovered {
            IndexInstallationPosture::RequireRecovered
        } else {
            IndexInstallationPosture::Register
        };
        register_primary_graph_indexes(&mut layout, &native, posture).map_err(|cause| {
            WorthQueryPrimaryGraphInstallationDenial::new(
                WorthQueryPrimaryGraphInstallationDenialKind::CheckpointRecoveryRejected,
                cause,
            )
        })?;
        Ok(Self {
            native,
            layout: Arc::new(layout),
            binding,
            managed_views,
            application_publication: None,
        })
    }

    pub(super) fn binding_identity(&self) -> &ApplicationSchemaBindingIdentity {
        &self.binding
    }

    pub(super) fn with_runtime<T>(
        &self,
        _execution: &worth_execution::ExecutionRequest<'_, '_>,
        read: impl FnOnce(&RelationalRuntime) -> T,
    ) -> T {
        read(&self.native)
    }

    pub(super) fn bind_application_publication(
        &mut self,
        receipt: &RelationalInitialSchemaInstallationReceipt,
    ) {
        self.application_publication = Some(Arc::new(
            super::super::root::application_publication::ApplicationPublication::installed(receipt),
        ));
    }

    pub(super) fn primary_index_ids(
        &self,
    ) -> Arc<[worth_relational::facade::indexes::DerivedIndexId]> {
        super::super::root::index_installation::primary_index_inventory(&self.layout)
    }
}

pub(in crate::domain_computation::primary_graph) struct PreparedPrimaryGraphMeaning {
    pub(in crate::domain_computation::primary_graph) source_initializer:
        Option<super::super::application_query::managed_index::SourceInitializationIssuer>,
    pub(in crate::domain_computation::primary_graph) resource_support:
        super::super::provider::WorthQueryPrimaryGraphResourceSupport,
    pub(in crate::domain_computation::primary_graph) recovered_publication:
        Option<WorthQueryPrimaryGraphPublication>,
    pub(in crate::domain_computation::primary_graph) recovered_relational_authority:
        Option<worth_relational::facade::durability::RecoveredRelationalRuntimeAuthority>,
    pub(in crate::domain_computation::primary_graph) recovered_checkpoint_restore_work:
        Option<worth_relational::facade::durability::CheckpointRestoreWork>,
    pub(in crate::domain_computation::primary_graph) invariant_installation_receipt:
        RelationalInitialSchemaInstallationReceipt,
    pub(in crate::domain_computation::primary_graph) expected_invariant_inventory_digest: [u8; 32],
    pub(in crate::domain_computation::primary_graph) typed_rows:
        super::super::typed_bootstrap::TypedBootstrapRows,
}

pub(in crate::domain_computation::primary_graph) struct PreparedPrimaryGraphInstallation {
    pub(in crate::domain_computation::primary_graph) graph: PreparedNativeGraph,
    pub(in crate::domain_computation::primary_graph) meaning: PreparedPrimaryGraphMeaning,
}

impl PreparedPrimaryGraphInstallation {
    pub(in crate::domain_computation::primary_graph) fn resource_support_ref(&self) -> &worth_query_admission::facade::resource_admission::WorthQueryExecutionResourceSupportSnapshot{
        self.meaning.resource_support.snapshot_ref()
    }

    pub(in crate::domain_computation::primary_graph) fn has_pending_codec_transition(
        &self,
    ) -> bool {
        self.meaning
            .recovered_relational_authority
            .as_ref()
            .is_some_and(|authority| authority.codec_transition_pending())
    }

    pub(in crate::domain_computation::primary_graph) fn into_bootstrap<
        Schema: ApplicationSchema,
    >(
        self,
        runtime: &WorthQueryExecutionRuntime,
        installed: &WorthQueryInstalledApplicationSchema<Schema>,
        product_world_resources: crate::domain_computation::execution_runtime::product_world::WorthQueryProductWorldResources,
    ) -> Result<WorthQueryPrimaryGraphBootstrap<Schema>, WorthQueryPrimaryGraphInstallationDenial>
    {
        if self.has_pending_codec_transition() {
            return Err(primary_graph_denial(
                WorthQueryPrimaryGraphInstallationDenialKind::CheckpointRecoveryRejected,
                "exclusive codec transition must finish before sharing the installed source",
            ));
        }
        let PreparedNativeGraph {
            native,
            layout,
            binding,
            managed_views,
            application_publication,
        } = self.graph;
        let mut graph = WorthQueryPrimaryGraph::from_installed_native(
            runtime.authority_identity(),
            binding,
            layout,
            native,
            product_world_resources.invalidation_resources(),
            managed_views
                as Arc<dyn worth_query_execution_lineage::facade::ports::ManagedDerivedViewPort>,
        )
        .with_workflow_retention(Arc::new(
            crate::domain_computation::primary_graph::WorkflowRetentionStore::new(),
        ));
        graph.set_application_publication(application_publication);
        Ok(self
            .meaning
            .into_bootstrap(runtime, installed, graph, product_world_resources))
    }
}

impl PreparedPrimaryGraphMeaning {
    pub(in crate::domain_computation::primary_graph) fn into_bootstrap<
        Schema: ApplicationSchema,
    >(
        self,
        runtime: &WorthQueryExecutionRuntime,
        installed: &WorthQueryInstalledApplicationSchema<Schema>,
        graph: WorthQueryPrimaryGraph,
        product_world_resources: crate::domain_computation::execution_runtime::product_world::WorthQueryProductWorldResources,
    ) -> WorthQueryPrimaryGraphBootstrap<Schema> {
        let invariant_anchored_entity_kinds =
            collect_invariant_anchored_entity_kinds(installed, graph.layout_ref());
        WorthQueryPrimaryGraphBootstrap {
            installed_operations: installed.installed_view().retain_operation_catalog(),
            value_bindings: installed.value_bindings().clone(),
            runtime_authority: runtime.authority_identity(),
            owner_declared_schema: installed.is_owner_declared(),
            installed_packages: runtime.retain_installed_packages(),
            graph,
            resource_support: self.resource_support,
            product_world_resources,
            bridge_policy: worth_runtime_bridge::facade::BridgeRuntimePolicy::operational(),
            signal_policy: None,
            rows: Vec::new(),
            external_identities: BTreeSet::new(),
            principal_identities: BTreeSet::new(),
            typed_rows: self.typed_rows,
            principal_keys: BTreeSet::new(),
            committed_principal_count: 0,
            committed_entity_count: 0,
            committed_relation_count: 0,
            last_seed_commit_id: None,
            seed_batch_failed: false,
            recovered_publication: self.recovered_publication,
            recovered_relational_authority: self.recovered_relational_authority,
            recovered_checkpoint_restore_work: self.recovered_checkpoint_restore_work,
            mutation_handlers: Default::default(),
            resources: Default::default(),
            managed_indexes: Default::default(),
            source_initializer: self.source_initializer,
            pending_source_initialization: None,
            program_activation_seed: None,
            program_activation: None,
            invariant_installation_receipt: self.invariant_installation_receipt,
            expected_invariant_inventory_digest: self.expected_invariant_inventory_digest,
            invariant_anchored_entity_kinds,
            seed_admission_time: None,
            _schema: PhantomData,
        }
    }
}

fn collect_invariant_anchored_entity_kinds<Schema: ApplicationSchema>(
    installed: &WorthQueryInstalledApplicationSchema<Schema>,
    layout: &WorthQueryPrimaryGraphLayout,
) -> BTreeSet<KindId> {
    use worth_query_declaration::facade::application_schema::{
        ApplicationInvariantEnforcement, ApplicationInvariantScopeTarget,
    };
    installed
        .invariants()
        .descriptors()
        .filter(|descriptor| {
            descriptor.enforcement() == ApplicationInvariantEnforcement::BlockCommit
        })
        .flat_map(|descriptor| {
            descriptor
                .read_closure()
                .iter()
                .chain(descriptor.applicability().iter())
        })
        .filter_map(|target| match target {
            ApplicationInvariantScopeTarget::Entity(name) => layout.entity_kind(name),
            ApplicationInvariantScopeTarget::Relation(_) => None,
        })
        .collect()
}
