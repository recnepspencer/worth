use super::super::pool::PoolInner;
use std::sync::{Arc, OnceLock, Weak};

use worth_store_physical_format::store_namespace::StableStoreIdentity;

use super::super::{
    PhysicalOperationAllocationScope, PhysicalResidencyDimension, PhysicalResidencyIncarnation,
};

#[path = "allocation_events/actualization.rs"]
mod actualization;
#[path = "allocation_events/boundary_facts.rs"]
mod boundary_facts;
#[path = "allocation_events/boundary_trace.rs"]
mod boundary_trace;
#[path = "allocation_events/trace_storage.rs"]
mod trace_storage;
pub(crate) use trace_storage::PreparedTracePage;
#[path = "allocation_events/release.rs"]
mod release;
pub(crate) use actualization::{
    PhysicalResidencyActualAllocationUnits, PhysicalResidencyAllocationActualization,
    PhysicalResidencyRequestedAllocationUnits,
};
use boundary_facts::PhysicalResidencyAllocationBoundaryFacts;
pub(crate) use boundary_trace::PhysicalResidencyAllocationBoundaryKind;
use boundary_trace::PhysicalResidencyAllocationOperation;
#[cfg(feature = "certification-test-authority")]
pub(crate) use boundary_trace::{
    PhysicalResidencyAllocationBoundaryEvent, PhysicalResidencyAllocationTrace,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PhysicalResidencyAllocationEventCounters {
    attempts: u64,
    admissions: u64,
    releases: u64,
    denials: u64,
    allocator_failures: u64,
    admitted_units: u64,
    released_units: u64,
    denied_units: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalResidencyAllocationEventSnapshot {
    store: StableStoreIdentity,
    pool: PhysicalResidencyIncarnation,
    dimensions: [PhysicalResidencyAllocationEventCounters; PhysicalResidencyDimension::COUNT],
}

#[derive(Debug, Clone)]
pub struct PhysicalResidencyAllocationEventObserver {
    owner: Weak<PoolInner>,
    final_evidence: Arc<OnceLock<FinalAllocationEvidence>>,
}

#[derive(Debug)]
pub(in crate::physical_runtime::cache::staging) struct FinalAllocationEvidence {
    pub(in crate::physical_runtime::cache::staging) snapshot:
        PhysicalResidencyAllocationEventSnapshot,
    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::cache::staging) trace: PhysicalResidencyAllocationTrace,
}

/// Allocation evidence lives inside the staging owner's existing state lock.
#[derive(Debug)]
pub(crate) struct PhysicalResidencyAllocationEventRecorder {
    dimensions: [PhysicalResidencyAllocationEventCounters; PhysicalResidencyDimension::COUNT],
    #[cfg(feature = "certification-test-authority")]
    next_sequence: u64,
    #[cfg(feature = "certification-test-authority")]
    events: trace_storage::EventTrace,
}

impl PhysicalResidencyAllocationEventRecorder {
    pub(crate) fn new() -> Self {
        Self {
            dimensions: [PhysicalResidencyAllocationEventCounters::default();
                PhysicalResidencyDimension::COUNT],
            #[cfg(feature = "certification-test-authority")]
            next_sequence: 1,
            #[cfg(feature = "certification-test-authority")]
            events: trace_storage::EventTrace::default(),
        }
    }

    pub(crate) fn snapshot(
        &self,
        store: StableStoreIdentity,
        pool: PhysicalResidencyIncarnation,
    ) -> PhysicalResidencyAllocationEventSnapshot {
        PhysicalResidencyAllocationEventSnapshot {
            store,
            pool,
            dimensions: self.dimensions,
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub(crate) fn trace(
        &self,
        store: StableStoreIdentity,
        pool: PhysicalResidencyIncarnation,
    ) -> PhysicalResidencyAllocationTrace {
        PhysicalResidencyAllocationTrace::new(store, pool, self.events.snapshot())
    }

    pub(crate) fn admit(&mut self, dimension: PhysicalResidencyDimension, units: u64) {
        self.admit_with_scope(dimension, None, units);
    }

    pub(crate) fn admit_scoped(
        &mut self,
        dimension: PhysicalResidencyDimension,
        scope: PhysicalOperationAllocationScope,
        units: u64,
    ) {
        self.admit_with_scope(dimension, Some(scope), units);
    }

    fn admit_with_scope(
        &mut self,
        dimension: PhysicalResidencyDimension,
        scope: Option<PhysicalOperationAllocationScope>,
        units: u64,
    ) {
        let counters = &mut self.dimensions[dimension.index()];
        counters.attempts += 1;
        counters.admissions += 1;
        counters.admitted_units = counters.admitted_units.saturating_add(units);
        self.record(PhysicalResidencyAllocationBoundaryFacts::admission(
            dimension, scope, units,
        ));
    }

    pub(crate) fn release(&mut self, dimension: PhysicalResidencyDimension, units: u64) {
        self.release_with_scope(dimension, None, units);
    }

    pub(crate) fn release_scoped(
        &mut self,
        dimension: PhysicalResidencyDimension,
        scope: PhysicalOperationAllocationScope,
        units: u64,
    ) {
        self.release_with_scope(dimension, Some(scope), units);
    }

    fn release_with_scope(
        &mut self,
        dimension: PhysicalResidencyDimension,
        scope: Option<PhysicalOperationAllocationScope>,
        units: u64,
    ) {
        if units == 0 {
            return;
        }
        let counters = &mut self.dimensions[dimension.index()];
        counters.releases += 1;
        counters.released_units = counters.released_units.saturating_add(units);
        self.record(PhysicalResidencyAllocationBoundaryFacts::release(
            dimension, scope, units,
        ));
    }

    pub(crate) fn deny_scoped(
        &mut self,
        dimension: PhysicalResidencyDimension,
        scope: PhysicalOperationAllocationScope,
        units: u64,
    ) {
        self.deny_with_scope(dimension, Some(scope), units);
    }

    fn deny_with_scope(
        &mut self,
        dimension: PhysicalResidencyDimension,
        scope: Option<PhysicalOperationAllocationScope>,
        units: u64,
    ) {
        let counters = &mut self.dimensions[dimension.index()];
        counters.attempts += 1;
        counters.denials += 1;
        counters.denied_units = counters.denied_units.saturating_add(units);
        self.record(PhysicalResidencyAllocationBoundaryFacts::denial(
            dimension, scope, units,
        ));
    }

    pub(crate) fn allocator_failure_scoped(
        &mut self,
        dimension: PhysicalResidencyDimension,
        scope: PhysicalOperationAllocationScope,
        units: u64,
    ) {
        self.allocator_failure_with_scope(dimension, Some(scope), units);
    }

    fn allocator_failure_with_scope(
        &mut self,
        dimension: PhysicalResidencyDimension,
        scope: Option<PhysicalOperationAllocationScope>,
        units: u64,
    ) {
        let counters = &mut self.dimensions[dimension.index()];
        counters.allocator_failures += 1;
        counters.releases += 1;
        counters.released_units = counters.released_units.saturating_add(units);
        self.record(PhysicalResidencyAllocationBoundaryFacts::allocator_failure(
            dimension, scope, units,
        ));
    }

    pub(crate) fn actualize_unscoped(
        &mut self,
        dimension: PhysicalResidencyDimension,
        requested_units: u64,
        actual_units: u64,
    ) {
        self.record(PhysicalResidencyAllocationBoundaryFacts {
            kind: PhysicalResidencyAllocationBoundaryKind::Actualization,
            dimension,
            scope: None,
            requested_units,
            actual_units,
            operation: None,
        });
    }

    pub(crate) fn actualize(&mut self, actualization: PhysicalResidencyAllocationActualization) {
        self.record(PhysicalResidencyAllocationBoundaryFacts::actualization(
            actualization,
        ));
    }

    #[cfg(feature = "certification-test-authority")]
    fn record(&mut self, facts: PhysicalResidencyAllocationBoundaryFacts) {
        let sequence = self.next_sequence;
        self.next_sequence = sequence
            .checked_add(1)
            .expect("allocation evidence sequence exhausted");
        self.events
            .push(PhysicalResidencyAllocationBoundaryEvent::new(
                sequence, facts,
            ));
    }

    #[cfg(not(feature = "certification-test-authority"))]
    fn record(&mut self, _: PhysicalResidencyAllocationBoundaryFacts) {}
}

impl PhysicalResidencyAllocationEventObserver {
    pub(in crate::physical_runtime::cache::staging) fn new(
        owner: &Arc<PoolInner>,
        final_evidence: &Arc<OnceLock<FinalAllocationEvidence>>,
    ) -> Self {
        Self {
            owner: Arc::downgrade(owner),
            final_evidence: Arc::clone(final_evidence),
        }
    }

    pub fn snapshot(&self) -> PhysicalResidencyAllocationEventSnapshot {
        match self.owner.upgrade() {
            Some(owner) => owner.allocation_event_snapshot(),
            None => self.final_evidence.wait().snapshot,
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub fn trace(&self) -> PhysicalResidencyAllocationTrace {
        match self.owner.upgrade() {
            Some(owner) => owner.allocation_event_trace(),
            None => self.final_evidence.wait().trace.clone(),
        }
    }
}

impl PhysicalResidencyAllocationEventSnapshot {
    pub const fn store(self) -> StableStoreIdentity {
        self.store
    }

    pub const fn pool(self) -> PhysicalResidencyIncarnation {
        self.pool
    }

    pub const fn for_dimension(
        self,
        dimension: PhysicalResidencyDimension,
    ) -> PhysicalResidencyAllocationEventCounters {
        self.dimensions[dimension.index()]
    }
}

impl PhysicalResidencyAllocationEventCounters {
    pub const fn attempts(self) -> u64 {
        self.attempts
    }

    pub const fn admissions(self) -> u64 {
        self.admissions
    }

    pub const fn releases(self) -> u64 {
        self.releases
    }

    pub const fn denials(self) -> u64 {
        self.denials
    }

    pub const fn allocator_failures(self) -> u64 {
        self.allocator_failures
    }

    pub const fn admitted_units(self) -> u64 {
        self.admitted_units
    }

    pub const fn released_units(self) -> u64 {
        self.released_units
    }

    pub const fn denied_units(self) -> u64 {
        self.denied_units
    }

    pub const fn active_units(self) -> u64 {
        self.admitted_units.saturating_sub(self.released_units)
    }
}
