//! Erasure preserves each original native read or effect owner's affinity.

use super::super::{WorthQueryInvariantEntityIdentity, WorthQueryInvariantMutationTarget};
use std::marker::PhantomData;
use std::sync::Arc;
use worth_relational::facade::transactions::EntityReference;

pub struct ErasedObserved {
    pub identity: WorthQueryInvariantEntityIdentity<(), ()>,
}
pub struct ErasedCandidate {
    pub reference: EntityReference,
    pub entity: String,
    pub created_effect: Option<usize>,
    pub program: Arc<()>,
}

/// An entity read at one basis. Views of another basis do not accept it.
pub struct ObservedEntity<E, Basis = super::CurrentBasis> {
    pub(crate) erased: ErasedObserved,
    marker: PhantomData<fn() -> (E, Basis)>,
}
impl<E, Basis> ObservedEntity<E, Basis> {
    pub(crate) fn observed(erased: ErasedObserved) -> Self {
        Self {
            erased,
            marker: PhantomData,
        }
    }
}
pub struct CandidateEntity<E> {
    pub(crate) erased: ErasedCandidate,
    pub(crate) marker: PhantomData<fn() -> E>,
}
pub struct ObservedTarget<E> {
    pub(crate) erased: WorthQueryInvariantMutationTarget<(), ()>,
    pub(crate) marker: PhantomData<fn() -> E>,
}

/// Crate-boundary internal ports for fragment-view entity handles. The caller
/// of `observed_at` states the basis the identity was read at.
/// Never exported on `worth-query-execution::facade` or Host.
pub trait FragmentObservedEntityInternalPort<E> {
    fn observed_at<Basis>(&self) -> ObservedEntity<E, Basis>;
}

pub trait FragmentCandidateEntityInternalPort<E>: Sized {
    fn from_erased(erased: ErasedCandidate) -> Self;
    fn erased_ref(&self) -> &ErasedCandidate;
}

impl<E> FragmentCandidateEntityInternalPort<E> for CandidateEntity<E> {
    fn from_erased(erased: ErasedCandidate) -> Self {
        Self {
            erased,
            marker: PhantomData,
        }
    }

    fn erased_ref(&self) -> &ErasedCandidate {
        &self.erased
    }
}

pub trait FragmentObservedTargetInternalPort<E>: Sized {
    fn from_erased(erased: WorthQueryInvariantMutationTarget<(), ()>) -> Self;
    fn erased_ref(&self) -> &WorthQueryInvariantMutationTarget<(), ()>;
}

impl<E> FragmentObservedTargetInternalPort<E> for ObservedTarget<E> {
    fn from_erased(erased: WorthQueryInvariantMutationTarget<(), ()>) -> Self {
        Self {
            erased,
            marker: PhantomData,
        }
    }

    fn erased_ref(&self) -> &WorthQueryInvariantMutationTarget<(), ()> {
        &self.erased
    }
}
