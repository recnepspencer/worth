use std::{marker::PhantomData, sync::Arc};

use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial;
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;
use worth_relational::facade::{
    identity::EntityId, runtime::RelationalAppliedCandidateReadQualification,
};

use crate::domain_computation::{
    authorization::WorthQueryOperationAdmissionIdentity,
    execution_runtime::WorthQueryRuntimeAuthorityIdentity,
};

use super::entity_identity::NativeIdentity;

/// An exact projected entity admitted for the later application effect phase.
/// It is minted only by the operation-typed invariant reader after validating
/// the entity against that reader's authority.
pub struct WorthQueryInvariantMutationTarget<Schema, Entity> {
    pub(crate) entity_id: EntityId,
    pub(crate) entity: Arc<str>,
    pub(crate) runtime_authority: WorthQueryRuntimeAuthorityIdentity,
    pub(crate) binding_identity: ApplicationSchemaBindingIdentity,
    pub(crate) admission_identity:
        crate::domain_computation::authorization::WorthQueryOperationAdmissionIdentity,
    pub(crate) phase:
        Option<worth_relational::facade::runtime::RelationalAppliedCandidateReadQualification>,
    _marker: PhantomData<fn() -> (Schema, Entity)>,
}

pub(crate) fn admit(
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

impl<Schema, Entity> WorthQueryInvariantMutationTarget<Schema, Entity> {
    pub fn entity_id(&self) -> EntityId {
        self.entity_id
    }

    pub fn entity(&self) -> &Arc<str> {
        &self.entity
    }

    pub fn runtime_authority(&self) -> WorthQueryRuntimeAuthorityIdentity {
        self.runtime_authority
    }

    pub fn binding_identity(&self) -> &ApplicationSchemaBindingIdentity {
        &self.binding_identity
    }

    pub fn admission_identity(&self) -> WorthQueryOperationAdmissionIdentity {
        self.admission_identity
    }

    pub fn phase(&self) -> Option<RelationalAppliedCandidateReadQualification> {
        self.phase
    }
}

impl<S, E> WorthQueryInvariantMutationTarget<S, E> {
    pub fn fragment_schema<Schema>(&self) -> WorthQueryInvariantMutationTarget<Schema, ()> {
        WorthQueryInvariantMutationTarget {
            entity_id: self.entity_id,
            entity: Arc::clone(&self.entity),
            runtime_authority: self.runtime_authority,
            binding_identity: self.binding_identity.clone(),
            admission_identity: self.admission_identity,
            phase: self.phase,
            _marker: PhantomData,
        }
    }
}
