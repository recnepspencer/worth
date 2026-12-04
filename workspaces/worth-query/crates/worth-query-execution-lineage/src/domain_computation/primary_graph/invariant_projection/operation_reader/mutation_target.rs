//! Mutation-target affinity checks have no application or entity type parameter.
use super::super::native_read::NativeIdentity;
use super::super::WorthQueryInvariantMutationTarget;
use crate::domain_computation::{
    authorization::WorthQueryOperationAdmissionIdentity,
    execution_runtime::WorthQueryRuntimeAuthorityIdentity,
};
use std::{marker::PhantomData, sync::Arc};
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
    target(
        identity,
        authority,
        projection.candidate_identity().map(|id| id.qualification()),
        runtime,
        binding,
        admission,
    )
}

pub fn target(
    identity: NativeIdentity<'_>,
    authority: u64,
    phase: Option<worth_relational::facade::runtime::RelationalAppliedCandidateReadQualification>,
    runtime: WorthQueryRuntimeAuthorityIdentity,
    binding: &ApplicationSchemaBindingIdentity,
    admission: Option<WorthQueryOperationAdmissionIdentity>,
) -> Result<WorthQueryInvariantMutationTarget<(), ()>, WorthQueryInvariantProjectionTraversalDenial>
{
    let admission_identity = admission.ok_or_else(|| {
        WorthQueryInvariantProjectionTraversalDenial::mutation_target_unavailable(
            identity.entity.as_ref(),
        )
    })?;
    if identity.authority != authority {
        return Err(
            WorthQueryInvariantProjectionTraversalDenial::foreign_identity(
                identity.entity.as_ref(),
            ),
        );
    }
    Ok(WorthQueryInvariantMutationTarget {
        entity_id: identity.entity_id,
        phase,
        entity: Arc::clone(identity.entity),
        runtime_authority: runtime,
        binding_identity: binding.clone(),
        admission_identity,
        _marker: PhantomData,
    })
}
impl WorthQueryInvariantMutationTarget<(), ()> {
    #[inline(always)]
    pub fn into_typed<S, E>(self) -> WorthQueryInvariantMutationTarget<S, E> {
        WorthQueryInvariantMutationTarget {
            entity_id: self.entity_id,
            phase: self.phase,
            entity: self.entity,
            runtime_authority: self.runtime_authority,
            binding_identity: self.binding_identity,
            admission_identity: self.admission_identity,
            _marker: PhantomData,
        }
    }
}

/// Target issuance is available only to the operation body's internal owner.
pub trait OperationMutationTargetPort<Schema> {
    fn restrict_opaque_projection_to_reads(&mut self);

    fn operation_mutation_target<Entity>(
        &self,
        identity: &super::WorthQueryInvariantEntityIdentity<Schema, Entity>,
    ) -> Result<
        super::WorthQueryInvariantMutationTarget<Schema, Entity>,
        worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial,
    >;

    fn decision_write_target<Entity>(
        &mut self,
        identity: &super::WorthQueryInvariantEntityIdentity<Schema, Entity>,
    ) -> Result<
        super::WorthQueryInvariantMutationTarget<Schema, Entity>,
        worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial,
    >;
}

impl<Schema: worth_query_installation::facade::ApplicationSchema, Operation>
    OperationMutationTargetPort<Schema>
    for super::WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Operation>
{
    fn restrict_opaque_projection_to_reads(&mut self) {
        self.opaque_read_only = true;
    }

    fn operation_mutation_target<Entity>(
        &self,
        identity: &super::WorthQueryInvariantEntityIdentity<Schema, Entity>,
    ) -> Result<
        super::WorthQueryInvariantMutationTarget<Schema, Entity>,
        worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial,
    > {
        self.admitted_mutation_target(identity)
    }

    fn decision_write_target<Entity>(
        &mut self,
        identity: &super::WorthQueryInvariantEntityIdentity<Schema, Entity>,
    ) -> Result<
        super::WorthQueryInvariantMutationTarget<Schema, Entity>,
        worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial,
    > {
        Self::decision_write_target(self, identity)
    }
}
