//! Mutation-target affinity checks have no application or entity type parameter.
use super::super::WorthQueryInvariantMutationTarget;
use crate::domain_computation::primary_graph::operation_body::entity_identity::NativeIdentity;
use crate::domain_computation::primary_graph::operation_body::mutation_target::admit;
use crate::domain_computation::{
    authorization::WorthQueryOperationAdmissionIdentity,
    execution_runtime::WorthQueryRuntimeAuthorityIdentity,
};
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial;
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;
pub(super) fn projection_target(
    identity: NativeIdentity<'_>,
    projection: &super::super::read_basis::NativeProjectionRead<'_>,
    authority: u64,
    runtime: WorthQueryRuntimeAuthorityIdentity,
    binding: &ApplicationSchemaBindingIdentity,
    admission: Option<WorthQueryOperationAdmissionIdentity>,
    opaque_read_only: bool,
) -> Result<WorthQueryInvariantMutationTarget<(), ()>, WorthQueryInvariantProjectionTraversalDenial>
{
    if opaque_read_only {
        return Err(
            WorthQueryInvariantProjectionTraversalDenial::mutation_target_unavailable(
                identity.entity.as_ref(),
            ),
        );
    }
    admit(
        identity,
        authority,
        projection.candidate_identity().map(|id| id.qualification()),
        runtime,
        binding,
        admission,
    )
}
