use super::super::{
    provider::{IngressBacking, WorthQueryApplicationResourceProvider},
    storage::{KeyedResourceSource, ResourceIngressLane, ResourceStorage},
};
use super::*;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphInstallationDenial as Denial;
use worth_execution::{ExecutionRequest, ExecutionRequestArrayBuilder};
use worth_query_installation::facade::WorthQueryInstalledApplicationResource;
use worth_runtime_bridge::facade::{
    BridgeConditionalRuntimeBuilder, BridgeOwnedAsyncRequestResponseDeclaration,
    BridgeOwnedAsyncResourcePolicies,
};

pub(in crate::domain_computation::primary_graph::application_resource) struct InstalledResourceBinding<
    Schema: ApplicationSchema,
    Binding: ApplicationResourceBinding<Schema>,
> {
    pub(in crate::domain_computation::primary_graph::application_resource) installed:
        WorthQueryInstalledApplicationResource<Schema, Binding>,
    pub(in crate::domain_computation::primary_graph::application_resource) provider:
        Arc<dyn WorthQueryApplicationResourceProvider<Schema, Binding, Role = Binding::Provider>>,
    pub(in crate::domain_computation::primary_graph::application_resource) clock:
        Arc<dyn ResourceClock>,
    pub(in crate::domain_computation::primary_graph::application_resource) storage:
        Arc<ResourceStorage>,
    pub(in crate::domain_computation::primary_graph::application_resource) prepared: BTreeMap<
        worth_query_installation::facade::WorthQueryResourceAccessPurpose,
        worth_query_admission::facade::graph_obligation::WorthQueryPreparedResourceReadGraphWork,
    >,
}

impl<Schema: ApplicationSchema, Binding: ApplicationResourceBinding<Schema>>
    InstalledResourceBinding<Schema, Binding>
{
    pub(super) fn install(
        execution: &ExecutionRequest<'_, '_>,
        builder: &mut BridgeConditionalRuntimeBuilder,
        support: &worth_query_admission::facade::resource_admission::WorthQueryExecutionResourceSupportSnapshot,
        installed: WorthQueryInstalledApplicationResource<Schema, Binding>,
        provider: Arc<
            dyn WorthQueryApplicationResourceProvider<Schema, Binding, Role = Binding::Provider>,
        >,
        clock: Arc<dyn ResourceClock>,
    ) -> Result<Self, Denial> {
        let parts = installed.definition().parts();
        let prepared = worth_query_installation::facade::WorthQueryResourceAccessPurpose::ALL
            .into_iter()
            .map(|purpose| {
                worth_query_admission::facade::graph_obligation::prepare_resource_read_graph_work(
                    &installed, purpose, support,
                )
                .map(|prepared| (purpose, prepared))
                .map_err(|cause| denial(format!("{cause:?}")))
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let policies = BridgeOwnedAsyncResourcePolicies::from(installed.policies());
        let limits = parts.limits;
        let live = usize::try_from(limits.maximum_live)
            .map_err(|_| denial("resource pool width overflow"))?;
        let retained = usize::try_from(limits.maximum_retained_results)
            .map_err(|_| denial("resource result width overflow"))?;
        let slots = usize::try_from(limits.ingress_slots_per_request)
            .map_err(|_| denial("resource ingress width overflow"))?;
        let frame_bytes = usize::try_from(limits.maximum_frame_bytes)
            .map_err(|_| denial("resource frame width overflow"))?;
        let identity = format!(
            "application-resource:{}:{}:{}",
            installed.binding_identity().package_identity().render_hex(),
            installed.binding_identity().schema_identity().render_hex(),
            Binding::IDENTITY
        );
        // This selects the Native payload family; actual typed installation,
        // exact source/attempt and provider verification remain admission truth.
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(identity.as_bytes());
        let payload_contract = u64::from_le_bytes(hash[..8].try_into().expect("SHA256 prefix"));
        let lanes = allocate_ingress_lanes(execution, live, slots, frame_bytes)?;
        let template = BridgeOwnedAsyncRequestResponseDeclaration::new(
            identity.as_str(),
            payload_contract,
            limits.maximum_frame_bytes,
            parts.policies.retry.maximum_attempts.get(),
            // Delay and timeout come from the complete policy bundle.
            0,
            0,
        )
        .with_resource_policies(policies)
        .with_managed_queue_capacity(
            std::num::NonZeroU64::new(u64::from(limits.ingress_slots_per_request))
                .expect("installed finite ingress"),
        )
        .with_process_local_retention();
        let sources = install_keyed_sources(execution, builder, live + retained, &template)?;
        let storage = ResourceStorage::allocate(execution, lanes, sources, retained)
            .map_err(|cause| denial(format!("{cause:?}")))?;
        Ok(Self {
            installed,
            provider,
            clock,
            storage,
            prepared,
        })
    }
}

fn install_keyed_sources(
    execution: &ExecutionRequest<'_, '_>,
    builder: &mut BridgeConditionalRuntimeBuilder,
    width: usize,
    template: &BridgeOwnedAsyncRequestResponseDeclaration,
) -> Result<worth_execution::ExecutionArray<KeyedResourceSource>, Denial> {
    let mut sources = ExecutionRequestArrayBuilder::allocate(*execution, width)
        .map_err(|cause| denial(format!("{cause:?}")))?;
    for index in 0..width {
        let key = u32::try_from(index).expect("installed row width fits u32");
        let source = template.clone().for_keyed_node(key);
        let description = source.description();
        let declaration = builder
            .install_owned_async_request_response(source)
            .map_err(|cause| denial(format!("{cause:?}")))?;
        sources
            .push(KeyedResourceSource {
                declaration,
                description,
            })
            .map_err(|cause| denial(format!("{cause:?}")))?;
    }
    sources.seal().map_err(|cause| denial(format!("{cause:?}")))
}

fn allocate_ingress_lanes(
    execution: &ExecutionRequest<'_, '_>,
    live: usize,
    slots: usize,
    frame_bytes: usize,
) -> Result<worth_execution::ExecutionArray<ResourceIngressLane>, Denial> {
    let mut lanes = ExecutionRequestArrayBuilder::allocate(*execution, live)
        .map_err(|cause| denial(format!("{cause:?}")))?;
    for index in 0..live {
        let ingress = IngressBacking::allocate(execution, slots, frame_bytes)
            .map_err(|cause| denial(format!("{cause:?}")))?;
        lanes
            .push(ResourceIngressLane::new(
                ingress,
                (index + 1 < live).then_some(index + 1),
            ))
            .map_err(|cause| denial(format!("{cause:?}")))?;
    }
    lanes.seal().map_err(|cause| denial(format!("{cause:?}")))
}
