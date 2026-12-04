use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex};

use worth_relational::facade::branch::{RelationalBranchBasisPort, RelationalBranchRetentionLease};
use worth_signal::facade::branch::{SignalBranchBasisPort, SignalBranchRetentionLease};

use crate::basis::AdmittedCompositeRuntimeWorldBasis;
use crate::budget::RuntimeWorldBudgetLimit;
use crate::history::CompositeRuntimeWorldCommit;
use crate::identity::RuntimeWorldOwnerIdentity;

use super::super::claim_counts::ComponentClaimCounts;
use super::super::component_obligation::{
    ObservationRetentionObligation, ProductHeadRetentionObligation,
};
#[cfg(test)]
use super::super::component_obligation::{
    PublicationRetentionObligation, RetainedPartialRetentionObligation, RetentionReleaseDenial,
};
use super::super::unique_component_pin::{ComponentBasisLeaseIdentity, ExactComponentBasisKey};
use super::super::ComponentClaimKind;
use super::RetentionObligationDenial;
#[cfg(test)]
mod test_counters;
#[cfg(test)]
use test_counters::RetentionTestCounters;

mod acquisition;
mod batch_acquisition;
mod capacity_reservation;
mod checkpoint_retirement;
mod claim_lifecycle;
mod history_claims;
mod inspection;

pub(crate) use capacity_reservation::ReservedComponentPinPairCapacity;

#[cfg(test)]
mod tests;

enum ComponentOwnerLease {
    Relational(RelationalBranchRetentionLease),
    Signal(SignalBranchRetentionLease),
}

#[derive(Debug)]
struct PinEntry {
    owner_lease: ComponentOwnerLease,
    counts: ComponentClaimCounts,
    lease_identity: ComponentBasisLeaseIdentity,
}

#[derive(Debug, Clone)]
enum FlightCompletion {
    Pending,
    Acquired,
    Released,
    AcquisitionDenied(RetentionObligationDenial),
}

#[derive(Debug)]
struct PinFlight {
    releasing: bool,
    completion: Mutex<FlightCompletion>,
    wake: Condvar,
}

impl PinFlight {
    fn new(releasing: bool) -> Self {
        Self {
            releasing,
            completion: Mutex::new(FlightCompletion::Pending),
            wake: Condvar::new(),
        }
    }

    fn wait(&self) -> FlightCompletion {
        let completion = self
            .completion
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.wake
            .wait_while(completion, |value| {
                matches!(value, FlightCompletion::Pending)
            })
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn finish(&self, completion: FlightCompletion) {
        let mut current = self
            .completion
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *current = completion;
        self.wake.notify_all();
    }
}

struct RegistryState<D, I, T>
where
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    owner_identity: RuntimeWorldOwnerIdentity,
    relational_port: RelationalBranchBasisPort,
    signal_port: SignalBranchBasisPort<D, I, T>,
    maximum_unique_pins: Option<usize>,
    maximum_in_flight_reservations: Option<usize>,
    active_reservations: usize,
    reserved_unique_slots: usize,
    reserved_in_flight_reservations: usize,
    active_obligations: usize,
    next_lease_ordinal: u64,
    entries: HashMap<ExactComponentBasisKey, PinEntry>,
    flights: HashMap<ExactComponentBasisKey, Arc<PinFlight>>,
    #[cfg(test)]
    costs: RetentionTestCounters,
}

impl<D, I, T> RegistryState<D, I, T>
where
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    fn unique_slots(&self) -> usize {
        // Each key occupies either a live entry or a flight. A release retains
        // its slot until the owner lease has settled and waiters are notified.
        self.entries.len() + self.flights.len()
    }
}

#[cfg(test)]
struct OwnerReleaseFailure {
    reason: RetentionReleaseDenial,
    lease: ComponentOwnerLease,
}

/// Concrete Runtime World retention authority. It stores only already-issued
/// weak component service ports and never recreates a component owner.
pub(crate) struct RuntimeWorldRetentionOwner<D, I, T>
where
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pins: Arc<ComponentPinRegistry<D, I, T>>,
    observations: Arc<super::super::observation_capacity::ObservationCapacity>,
}

/// The original registry allocation is also the control carried by pin claims.
struct ComponentPinRegistry<D, I, T>
where
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    state: Mutex<RegistryState<D, I, T>>,
}

impl<D, I, T> ComponentPinRegistry<D, I, T>
where
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    fn lock(&self) -> std::sync::MutexGuard<'_, RegistryState<D, I, T>> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }
}

impl<D, I, T> Clone for RuntimeWorldRetentionOwner<D, I, T>
where
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    fn clone(&self) -> Self {
        Self {
            pins: Arc::clone(&self.pins),
            observations: Arc::clone(&self.observations),
        }
    }
}

impl<D, I, T> fmt::Debug for RuntimeWorldRetentionOwner<D, I, T>
where
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimeWorldRetentionOwner")
            .finish_non_exhaustive()
    }
}

impl<D, I, T> RuntimeWorldRetentionOwner<D, I, T>
where
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(crate) fn new(
        owner_identity: RuntimeWorldOwnerIdentity,
        relational_port: RelationalBranchBasisPort,
        signal_port: SignalBranchBasisPort<D, I, T>,
        unique_pin_limit: RuntimeWorldBudgetLimit,
        reservation_limit: RuntimeWorldBudgetLimit,
        observation_limit: RuntimeWorldBudgetLimit,
    ) -> Self {
        let state = RegistryState {
            owner_identity,
            relational_port,
            signal_port,
            maximum_unique_pins: unique_pin_limit.get(),
            maximum_in_flight_reservations: reservation_limit.get(),
            active_reservations: 0,
            reserved_unique_slots: 0,
            reserved_in_flight_reservations: 0,
            active_obligations: 0,
            next_lease_ordinal: 0,
            entries: HashMap::new(),
            flights: HashMap::new(),
            #[cfg(test)]
            costs: RetentionTestCounters::default(),
        };
        Self {
            pins: Arc::new(ComponentPinRegistry {
                state: Mutex::new(state),
            }),
            observations: super::super::observation_capacity::ObservationCapacity::new(
                owner_identity,
                observation_limit,
            ),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, RegistryState<D, I, T>> {
        self.pins.lock()
    }

    pub(crate) fn issue_observation(
        &self,
        commit: &CompositeRuntimeWorldCommit,
    ) -> Result<ObservationRetentionObligation, RetentionObligationDenial> {
        let capacity = self.reserve_observation()?;
        self.issue_reserved_observation(commit, capacity)
    }

    pub(crate) fn active_observation_count(&self) -> usize {
        self.observations.active()
    }

    pub(crate) fn reserve_observation(
        &self,
    ) -> Result<super::super::ReservedObservationCapacity, RetentionObligationDenial> {
        self.observations.reserve()
    }

    pub(crate) fn issue_reserved_observation(
        &self,
        commit: &CompositeRuntimeWorldCommit,
        capacity: super::super::ReservedObservationCapacity,
    ) -> Result<ObservationRetentionObligation, RetentionObligationDenial> {
        self.issue_retained_observation(commit, &mut Some(capacity))
    }

    /// Keep the original reservation in its custody until both component pins
    /// have been acquired. A failed preparation can retry without readmission.
    pub(crate) fn issue_retained_observation(
        &self,
        commit: &CompositeRuntimeWorldCommit,
        capacity: &mut Option<super::super::ReservedObservationCapacity>,
    ) -> Result<ObservationRetentionObligation, RetentionObligationDenial> {
        assert_eq!(
            capacity
                .as_ref()
                .expect("reserved observation")
                .owner_identity(),
            self.lock().owner_identity
        );
        let pair = self.issue_pair(commit.basis(), ComponentClaimKind::AdmittedObservation)?;
        Ok(ObservationRetentionObligation::owner_issued(
            commit,
            pair,
            capacity.take().expect("the original reservation"),
        ))
    }

    #[cfg(test)]
    pub(crate) fn issue_publication(
        &self,
        basis: &AdmittedCompositeRuntimeWorldBasis,
    ) -> Result<PublicationRetentionObligation, RetentionObligationDenial> {
        self.issue_pair(basis, ComponentClaimKind::ActivePublicationAttempt)
            .map(PublicationRetentionObligation::owner_issued)
    }

    pub(crate) fn issue_product_head(
        &self,
        basis: &AdmittedCompositeRuntimeWorldBasis,
    ) -> Result<ProductHeadRetentionObligation, RetentionObligationDenial> {
        self.issue_pair(basis, ComponentClaimKind::ProductBranchHead)
            .map(ProductHeadRetentionObligation::owner_issued)
    }

    #[cfg(test)]
    pub(crate) fn issue_retained_partial(
        &self,
        basis: &AdmittedCompositeRuntimeWorldBasis,
    ) -> Result<RetainedPartialRetentionObligation, RetentionObligationDenial> {
        self.issue_pair(basis, ComponentClaimKind::ProductUnpublishedOwnerEffects)
            .map(RetainedPartialRetentionObligation::owner_issued)
    }

    #[cfg(test)]
    pub(crate) fn active_component_obligation_count(&self) -> usize {
        self.lock().active_obligations
    }

    #[cfg(test)]
    pub(crate) fn unique_pin_count(&self) -> usize {
        self.lock().unique_slots()
    }

    #[cfg(test)]
    pub(crate) fn in_flight_acquisition_count(&self) -> usize {
        self.lock().active_reservations
    }

    #[cfg(test)]
    pub(crate) fn reserved_unique_pin_capacity(&self) -> usize {
        self.lock().reserved_unique_slots
    }

    #[cfg(test)]
    pub(crate) fn reserved_in_flight_acquisition_capacity(&self) -> usize {
        self.lock().reserved_in_flight_reservations
    }

    #[cfg(test)]
    pub(crate) fn cost_snapshot(&self) -> RetentionTestCounters {
        self.lock().costs
    }
}

impl std::fmt::Debug for ComponentOwnerLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Relational(value) => f.debug_tuple("Relational").field(value).finish(),
            Self::Signal(value) => f.debug_tuple("Signal").field(value).finish(),
        }
    }
}
