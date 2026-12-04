//! Schema erasure retains the exact projection and operation affinities.

use super::super::fragment_view::{
    entity::FragmentObservedEntityInternalPort, ErasedObserved, ObservedEntity,
};
use super::WorthQueryInvariantEntityIdentity;
use std::marker::PhantomData;
use std::sync::Arc;

impl<S, E> WorthQueryInvariantEntityIdentity<S, E> {
    pub fn for_fragment(&self) -> ObservedEntity<E> {
        self.observed_at()
    }
}

impl<S, E> FragmentObservedEntityInternalPort<E> for WorthQueryInvariantEntityIdentity<S, E> {
    fn observed_at<Basis>(&self) -> ObservedEntity<E, Basis> {
        ObservedEntity::observed(ErasedObserved {
            identity: self.fragment_schema::<()>(),
        })
    }
}
