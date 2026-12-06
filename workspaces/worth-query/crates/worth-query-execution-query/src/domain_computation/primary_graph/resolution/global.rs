//! Global principal resolution uses the same enabled mapping and target checks.
use super::{
    admitted::{resolve_mapping_and_target, AdmittedPrincipalResolutionStop},
    admitted_lookup::PrincipalLookup,
    WorthQueryPrimaryPrincipalBindingLayout, WorthQueryPrincipalResolutionMode,
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_relational::facade::identity::EntityId;
use worth_runtime_world::facade::GlobalRelationalRead;

pub fn resolve_global_actor(
    request: &ExecutionRequest<'_, '_>,
    source: &GlobalRelationalRead<'_>,
    layout: &WorthQueryPrimaryPrincipalBindingLayout,
    expected_identity: &AspectValue,
) -> Result<(EntityId, AspectValue), AdmittedPrincipalResolutionStop> {
    let (_, target, _) = resolve_mapping_and_target(
        request,
        source.visibility(),
        PrincipalLookup {
            layout,
            expected_identity,
            mode: WorthQueryPrincipalResolutionMode::Ordinary,
        },
        |lookup, parity| source.lookup_field(lookup, parity, request),
    )?;
    Ok((target.target, target.principal_identity))
}
