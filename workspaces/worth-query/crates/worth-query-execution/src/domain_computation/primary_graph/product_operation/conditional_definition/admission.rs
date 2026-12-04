//! One definition successor issuer for selected entries and admitted handlers.
use worth_query_execution_contracts::facade::WorthQueryApplicationConditionalDefinitionAdmissionDenial;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use crate::domain_computation::primary_graph::product_operation::conditional_definition::application_change::WorthQueryAdmittedApplicationConditionalDefinitionRuntimeExt as _;
use super::*;
use crate::basis::WorthQueryProductBranchLease;
use crate::domain_computation::primary_graph::{
    conditional_operation::QueryAuthoredPredicateProvider, WorthQueryPrimaryGraphApplicationRuntime,
};

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(in crate::domain_computation::primary_graph) fn admit_conditional_definition_on_product<
        Node,
        Clock,
        Provider,
    >(
        &self,
        product: &WorthQueryProductBranchLease,
        handle: &WorthQueryConditionalClockHandle<Schema, Node, Clock>,
        provider: Arc<Provider>,
    ) -> Result<
        WorthQueryAdmittedApplicationConditionalDefinition,
        WorthQueryApplicationConditionalDefinitionAdmissionDenial,
    >
    where
        Node: 'static,
        Provider: WorthQueryAuthoredHostConditionalPredicateProvider<Node>,
    {
        // The Bridge basis check belongs to the commit, after its key resolves.
        let successor = match definition_request(self, product, handle, provider) {
            Ok(successor) => Ok(successor),
            Err(WorthQueryConditionalDefinitionPublicationDenial::BridgePreparation(cause)) => {
                Err(cause)
            }
            Err(WorthQueryConditionalDefinitionPublicationDenial::ForeignConditionalOperation) => {
                return Err(
                    WorthQueryApplicationConditionalDefinitionAdmissionDenial::ForeignConditionalOperation,
                )
            }
            Err(WorthQueryConditionalDefinitionPublicationDenial::SharedForkSignalBasis) => {
                return Err(WorthQueryApplicationConditionalDefinitionAdmissionDenial::SharedForkSignalBasis);
            }
            Err(_) => unreachable!("definition preparation does not publish"),
        };
        Ok(WorthQueryAdmittedApplicationConditionalDefinition::new(
            self.inner(),
            product,
            *handle.binding_identity_digest(),
            successor,
        ))
    }
}

pub(super) fn definition_request<Schema: ApplicationSchema, Node: 'static, Clock, Provider>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    product: &WorthQueryProductBranchLease,
    handle: &WorthQueryConditionalClockHandle<Schema, Node, Clock>,
    provider: Arc<Provider>,
) -> Result<
    (
        Arc<worth_runtime_bridge::facade::BridgeInstalledConditionalLowering>,
        worth_runtime_bridge::facade::BridgeOwnedConditionalInstallationRequest,
    ),
    WorthQueryConditionalDefinitionPublicationDenial,
>
where
    Provider: WorthQueryAuthoredHostConditionalPredicateProvider<Node>,
{
    if application
        .inner
        .runtime
        .product_runtime_ref()
        .environment_of(product.branch_identity().name().as_str())
        .is_some()
    {
        return Err(WorthQueryConditionalDefinitionPublicationDenial::SharedForkSignalBasis);
    }
    let bridge_root = application
        .inner
        .runtime
        .bridge_ref()
        .conditional_operations();
    let bridge = bridge_root
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (predecessor, authored) = if let Some(route) = application
        .conditional_cleanup
        .routes
        .definitions
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .route(handle.binding_identity(), handle.lease())
    {
        (
            route
                .admit_signal_basis(&bridge, product.signal_basis())
                .map_err(WorthQueryConditionalDefinitionPublicationDenial::BridgePreparation)?
                .installed_lowering(),
            true,
        )
    } else {
        let operation = application
            .conditional_cleanup
            .routes
            .operations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .admit_clock(handle.binding_identity(), handle.lease())
            .ok_or(WorthQueryConditionalDefinitionPublicationDenial::ForeignConditionalOperation)?;
        let (binding, authored) = bridge
            .with_view(product.signal_basis(), |view| {
                operation.admit_operation_binding(&view, product.signal_basis())
            })
            .map_err(WorthQueryConditionalDefinitionPublicationDenial::BridgePreparation)?
            .map_err(WorthQueryConditionalDefinitionPublicationDenial::BridgePreparation)?;
        (binding.installed_lowering(), authored)
    };
    let request = if authored {
        let source =
            worth_query_installation::facade::WorthQueryAuthoredHostPredicateBinding::from_provider(
                provider,
            );
        let provider = QueryAuthoredPredicateProvider::new(
            source,
            Arc::from(predecessor.contract().identity()),
            Arc::clone(handle.node_authority()),
        );
        match predecessor.contract().condition() {
            worth_runtime_bridge::facade::BridgeConditionalCondition::RuntimePredicate => {
                predecessor.successor_with_authored_condition_provider(provider)
            }
            worth_runtime_bridge::facade::BridgeConditionalCondition::Always
            | worth_runtime_bridge::facade::BridgeConditionalCondition::AspectFiltered
            | worth_runtime_bridge::facade::BridgeConditionalCondition::DeltaThreshold(_)
            | worth_runtime_bridge::facade::BridgeConditionalCondition::OnDemand
            | worth_runtime_bridge::facade::BridgeConditionalCondition::TemporalWake => {
                predecessor.successor_with_authored_wake_provider(provider)
            }
        }
    } else {
        predecessor.successor_with_wake_provider(
            crate::domain_computation::primary_graph::conditional_operation::QueryTemporalPredicateProvider::<Node, Provider>::new(
                provider, Arc::clone(handle.node_authority())))
    };
    Ok((predecessor, request))
}
