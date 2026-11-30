//! Schema erasure retains the exact projection and operation affinities.

use super::super::fragment_view::{
    entity::FragmentObservedEntityInternalPort, ErasedObserved, ObservedEntity,
};
use super::{WorthQueryInvariantEntityIdentity, WorthQueryInvariantMutationTarget};
use std::marker::PhantomData;
use std::sync::Arc;

impl<S, E> WorthQueryInvariantEntityIdentity<S, E> {
    pub fn for_fragment(&self) -> ObservedEntity<E> {
        self.observed_at()
    }
    pub(crate) fn fragment_schema<Schema>(&self) -> WorthQueryInvariantEntityIdentity<Schema, ()> {
        WorthQueryInvariantEntityIdentity {
            entity_id: self.entity_id,
            kind: self.kind,
            entity: Arc::clone(&self.entity),
            authority_identity: self.authority_identity,
            phase: self.phase,
            _marker: PhantomData,
        }
    }
}

impl<S, E> FragmentObservedEntityInternalPort<E> for WorthQueryInvariantEntityIdentity<S, E> {
    fn observed_at<Basis>(&self) -> ObservedEntity<E, Basis> {
        ObservedEntity::observed(ErasedObserved {
            identity: self.fragment_schema::<()>(),
        })
    }
}

impl<S, E> WorthQueryInvariantMutationTarget<S, E> {
    pub(crate) fn fragment_schema<Schema>(&self) -> WorthQueryInvariantMutationTarget<Schema, ()> {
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
