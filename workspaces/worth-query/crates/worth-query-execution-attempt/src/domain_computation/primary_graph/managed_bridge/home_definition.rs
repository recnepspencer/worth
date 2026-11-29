//! Native publication and conditional aspect bindings before Store attaches Relational.
use super::*;
use worth_runtime_bridge::facade::UnattachedRelationalBridgeBuilder;

pub fn prepare_home_program_mappings<Schema: ApplicationSchema>(
    incumbent: &RuntimeBridge,
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    layout: &super::super::schema_layout::WorthQueryPrimaryGraphLayout,
) -> Result<RuntimeBridge, WorthQueryPrimaryGraphInstallationDenial> {
    let aspects = application_aspect_registrations(schema, layout)?;
    incumbent
        .with_uninstalled_home_program_mappings(Vec::new(), aspects)
        .map_err(|cause| bridge_denial(format!("Home successor mappings refused: {cause:?}")))
}

pub fn prepare_home_bridge_definition<Schema: ApplicationSchema>(
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    layout: &super::super::schema_layout::WorthQueryPrimaryGraphLayout,
    policy: BridgeRuntimePolicy,
) -> Result<UnattachedRelationalBridgeBuilder, WorthQueryPrimaryGraphInstallationDenial> {
    let aspects = application_aspect_registrations(schema, layout)?;
    let builder = RuntimeBridgeBuilder::new()
        .with_policy(policy)
        .with_native_publications()
        .register_source(SourceDeclaration::new(
            SourceDeclarationIdentity::from_stable_name("primary-application-source"),
            BridgeTruthViewSelector::branch_head(
                super::super::application_branch::primary_truth_branch_identity(),
            ),
            BridgeSourceCapabilitySet::new(vec![
                BridgeSourceCapability::SnapshotRead,
                BridgeSourceCapability::BranchRead,
            ]),
        ))
        .without_patch_routing();
    Ok(aspects.into_iter().fold(builder, |builder, aspect| {
        builder.register_aspect_mapping(aspect)
    }))
}
