use std::sync::Arc;

use worth_query_installation::facade::{
    WorthQueryConditionalConditionClass, WorthQueryInstalledApplicationConditionalNode,
    WorthQueryInstalledGraphParticipationAuthority,
};
use worth_runtime_bridge::facade::{
    BridgeConditionalProviderSet, BridgeOwnedConditionalInstallationRequest,
};

use super::{
    bridge_denial, QueryAuthoredConditionalComputeProvider, QueryOutputReadinessPredicate,
    WorthQueryConditionalRuntimeInstallationDenial,
};

pub fn prepare_dependency_conditional_installation<
    Schema,
    ApplicationOperation,
    Input,
    D,
    O,
    F,
    Node,
>(
    node: &WorthQueryInstalledApplicationConditionalNode<
        Schema,
        ApplicationOperation,
        Input,
        D,
        O,
        F,
        Node,
    >,
    graph: &WorthQueryInstalledGraphParticipationAuthority,
    definition_providers: Option<BridgeConditionalProviderSet>,
) -> Result<BridgeOwnedConditionalInstallationRequest, WorthQueryConditionalRuntimeInstallationDenial>
where
    Node: 'static,
{
    let condition = node.declaration().condition();
    let contract = super::lower_dependency_contract(node.declaration())?;
    let dependencies = super::dependency_candidates(node, graph)?;
    let portable_node: Arc<str> = Arc::from(node.declaration().identity());
    let default_providers =
        match condition.class() {
            WorthQueryConditionalConditionClass::AspectFiltered => {
                output_readiness_providers::<Node, _>(
                    Arc::clone(&portable_node),
                    QueryOutputReadinessPredicate::new(
                        Arc::from(node.authority_identity()),
                        portable_node,
                        condition.dependencies().len(),
                    ),
                )
            }
            WorthQueryConditionalConditionClass::AlwaysEligible
            | WorthQueryConditionalConditionClass::DeltaThreshold => {
                BridgeConditionalProviderSet::new().authored_compute(
                    QueryAuthoredConditionalComputeProvider::<Node>::new(portable_node, None),
                )
            }
            _ => return Err(bridge_denial(
                "output readiness requires an always, aspect-filtered or delta-threshold condition",
            )),
        };
    let providers = super::bind_output_comparator(
        node.declaration(),
        definition_providers.unwrap_or(default_providers),
        node.retain_output_comparator_for_runtime(),
    )?;
    Ok(BridgeOwnedConditionalInstallationRequest {
        contract,
        location: super::lower_location(node.location()),
        dependencies,
        providers,
    })
}

pub fn output_readiness_providers<Node: 'static, Predicate>(
    portable_node: Arc<str>,
    condition: Predicate,
) -> BridgeConditionalProviderSet
where
    Predicate: worth_runtime_bridge::facade::BridgeConditionalConditionProvider
        + worth_runtime_bridge::facade::BridgeAuthoredConditionalProvider,
{
    BridgeConditionalProviderSet::new()
        .authored_condition(condition)
        .authored_compute(QueryAuthoredConditionalComputeProvider::<Node>::new(
            portable_node,
            None,
        ))
}
