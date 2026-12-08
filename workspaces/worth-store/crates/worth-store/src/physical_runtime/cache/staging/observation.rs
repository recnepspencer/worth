pub(super) use allocation_events::FinalAllocationEvidence;
#[path = "observation/allocation_events.rs"]
mod allocation_events;
pub(crate) use allocation_events::PreparedTracePage;
#[path = "observation/resource_accounting.rs"]
mod resource_accounting;

pub(crate) use allocation_events::{
    PhysicalResidencyActualAllocationUnits, PhysicalResidencyAllocationActualization,
    PhysicalResidencyAllocationEventRecorder, PhysicalResidencyRequestedAllocationUnits,
};
#[cfg(feature = "certification-test-authority")]
pub(crate) use allocation_events::{
    PhysicalResidencyAllocationBoundaryEvent, PhysicalResidencyAllocationBoundaryKind,
    PhysicalResidencyAllocationTrace,
};
pub(crate) use allocation_events::{
    PhysicalResidencyAllocationEventCounters, PhysicalResidencyAllocationEventObserver,
    PhysicalResidencyAllocationEventSnapshot,
};
pub(crate) use resource_accounting::{PhysicalFrameRemoval, PhysicalResidencyAccounting};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PhysicalResidencyCounters {
    metadata_bytes: u64,
    peak_metadata_bytes: u64,
    resident_bytes: u64,
    peak_resident_bytes: u64,
    dirty_replacement_bytes: u64,
    peak_dirty_replacement_bytes: u64,
    frame_entries: u32,
    peak_frame_entries: u32,
    pinned_frames: u32,
    peak_pinned_frames: u32,
    pin_leases: u32,
    peak_pin_leases: u32,
    dirty_frames: u32,
    peak_dirty_frames: u32,
    candidate_frames: u32,
    peak_candidate_frames: u32,
    active_loading_frames: u32,
    active_writeback_claims: u32,
    peak_writeback_claims: u32,
    active_operation_bytes: u64,
    peak_operation_bytes: u64,
    peak_admitted_bytes: u64,
    hits: u64,
    faults: u64,
    coalesced_waiters: u64,
    source_loads: u64,
    evictions: u64,
    eviction_candidate_inspections: u64,
    administrative_drains: u64,
    writebacks: u64,
    candidate_publications: u64,
    copied_bytes: u64,
    copy_operations: u64,
    maximum_copy_width: u64,
    dirty_transitions: u64,
    denials: u64,
    identity_transitions: u64,
    speculative_attempts: [u64; 1],
    speculative_admissions: [u64; 1],
    speculative_completions: [u64; 1],
    speculative_denials: [u64; 1],
    active_speculative_frames: [u32; 1],
    peak_speculative_frames: [u32; 1],
    operation_scope_bytes: [u64; 7],
    peak_operation_scope_bytes: [u64; 7],
}

impl PhysicalResidencyCounters {
    pub(super) fn with_cache(
        mut self,
        cache: crate::physical_runtime::cache::FrameCacheActivity,
    ) -> Self {
        self.resident_bytes += cache.stats.resident_bytes;
        self.peak_resident_bytes = self
            .peak_resident_bytes
            .max(cache.peak_resident_bytes)
            .max(self.resident_bytes);
        self.pinned_frames = self
            .pinned_frames
            .saturating_add(u32::try_from(cache.stats.pinned_frames).unwrap_or(u32::MAX));
        self.pin_leases = self
            .pin_leases
            .saturating_add(u32::try_from(cache.pin_leases).unwrap_or(u32::MAX));
        self.peak_pinned_frames = self.peak_pinned_frames.max(self.pinned_frames);
        self.peak_pin_leases = self.peak_pin_leases.max(self.pin_leases);
        self.hits += cache.stats.hits;
        self.faults += cache.stats.misses;
        self.source_loads += cache.source_loads;
        self.evictions += cache.stats.evictions;
        self.eviction_candidate_inspections += cache.eviction_candidate_inspections;
        self.copy_operations += cache.copy_operations;
        self.copied_bytes += cache.copied_bytes;
        self.maximum_copy_width = self.maximum_copy_width.max(cache.maximum_copy_width);
        self
    }

    /// Accounted frame-table metadata charge: actual retained vector backing,
    /// fixed pool state, and conservative modeled lookup-index storage.
    /// This is not an exact allocator census of the entire pool.
    pub const fn metadata_bytes(self) -> u64 {
        self.metadata_bytes
    }
    pub const fn peak_metadata_bytes(self) -> u64 {
        self.peak_metadata_bytes
    }
    pub const fn resident_bytes(self) -> u64 {
        self.resident_bytes
    }
    pub const fn peak_resident_bytes(self) -> u64 {
        self.peak_resident_bytes
    }
    pub const fn dirty_replacement_bytes(self) -> u64 {
        self.dirty_replacement_bytes
    }
    pub const fn peak_dirty_replacement_bytes(self) -> u64 {
        self.peak_dirty_replacement_bytes
    }
    pub const fn frame_entries(self) -> u32 {
        self.frame_entries
    }
    pub const fn peak_frame_entries(self) -> u32 {
        self.peak_frame_entries
    }
    pub const fn pinned_frames(self) -> u32 {
        self.pinned_frames
    }
    pub const fn peak_pinned_frames(self) -> u32 {
        self.peak_pinned_frames
    }
    pub const fn pin_leases(self) -> u32 {
        self.pin_leases
    }
    pub const fn peak_pin_leases(self) -> u32 {
        self.peak_pin_leases
    }
    pub const fn dirty_frames(self) -> u32 {
        self.dirty_frames
    }
    pub const fn peak_dirty_frames(self) -> u32 {
        self.peak_dirty_frames
    }
    pub const fn candidate_frames(self) -> u32 {
        self.candidate_frames
    }
    pub const fn peak_candidate_frames(self) -> u32 {
        self.peak_candidate_frames
    }
    pub const fn active_loading_frames(self) -> u32 {
        self.active_loading_frames
    }
    pub const fn active_writeback_claims(self) -> u32 {
        self.active_writeback_claims
    }
    pub const fn peak_writeback_claims(self) -> u32 {
        self.peak_writeback_claims
    }
    pub const fn active_operation_bytes(self) -> u64 {
        self.active_operation_bytes
    }
    pub const fn peak_operation_bytes(self) -> u64 {
        self.peak_operation_bytes
    }
    pub const fn admitted_bytes(self) -> u64 {
        self.metadata_bytes
            .saturating_add(self.resident_bytes)
            .saturating_add(self.dirty_replacement_bytes)
            .saturating_add(self.active_operation_bytes)
    }
    pub const fn peak_admitted_bytes(self) -> u64 {
        self.peak_admitted_bytes
    }
    pub const fn hits(self) -> u64 {
        self.hits
    }
    pub const fn faults(self) -> u64 {
        self.faults
    }
    pub const fn coalesced_waiters(self) -> u64 {
        self.coalesced_waiters
    }
    pub const fn source_loads(self) -> u64 {
        self.source_loads
    }
    pub const fn evictions(self) -> u64 {
        self.evictions
    }
    pub const fn eviction_candidate_inspections(self) -> u64 {
        self.eviction_candidate_inspections
    }
    pub const fn administrative_drains(self) -> u64 {
        self.administrative_drains
    }
    pub const fn writebacks(self) -> u64 {
        self.writebacks
    }
    pub const fn candidate_publications(self) -> u64 {
        self.candidate_publications
    }
    pub const fn copied_bytes(self) -> u64 {
        self.copied_bytes
    }
    pub const fn copy_operations(self) -> u64 {
        self.copy_operations
    }
    pub const fn maximum_copy_width(self) -> u64 {
        self.maximum_copy_width
    }
    pub const fn dirty_transitions(self) -> u64 {
        self.dirty_transitions
    }
    pub const fn denials(self) -> u64 {
        self.denials
    }
    pub const fn identity_transitions(self) -> u64 {
        self.identity_transitions
    }
    pub const fn speculative_attempts(
        self,
        kind: crate::physical_runtime::cache::staging::PhysicalSpeculativeWorkKind,
    ) -> u64 {
        self.speculative_attempts[speculative_index(kind)]
    }
    pub const fn speculative_admissions(
        self,
        kind: crate::physical_runtime::cache::staging::PhysicalSpeculativeWorkKind,
    ) -> u64 {
        self.speculative_admissions[speculative_index(kind)]
    }
    pub const fn speculative_completions(
        self,
        kind: crate::physical_runtime::cache::staging::PhysicalSpeculativeWorkKind,
    ) -> u64 {
        self.speculative_completions[speculative_index(kind)]
    }
    pub const fn speculative_denials(
        self,
        kind: crate::physical_runtime::cache::staging::PhysicalSpeculativeWorkKind,
    ) -> u64 {
        self.speculative_denials[speculative_index(kind)]
    }
    pub const fn active_speculative_frames(
        self,
        kind: crate::physical_runtime::cache::staging::PhysicalSpeculativeWorkKind,
    ) -> u32 {
        self.active_speculative_frames[speculative_index(kind)]
    }
    pub const fn peak_speculative_frames(
        self,
        kind: crate::physical_runtime::cache::staging::PhysicalSpeculativeWorkKind,
    ) -> u32 {
        self.peak_speculative_frames[speculative_index(kind)]
    }
    pub const fn active_operation_bytes_for(
        self,
        scope: super::PhysicalOperationAllocationScope,
    ) -> u64 {
        self.operation_scope_bytes[scope.index()]
    }
    pub const fn peak_operation_bytes_for(
        self,
        scope: super::PhysicalOperationAllocationScope,
    ) -> u64 {
        self.peak_operation_scope_bytes[scope.index()]
    }
}

pub(crate) const fn speculative_index(
    kind: crate::physical_runtime::cache::staging::PhysicalSpeculativeWorkKind,
) -> usize {
    match kind {
        crate::physical_runtime::cache::staging::PhysicalSpeculativeWorkKind::WriteBehind => 0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalResidencyShutdown {
    counters: PhysicalResidencyCounters,
    staged_pin_leases: u32,
}

impl PhysicalResidencyShutdown {
    pub(super) fn new(
        staging: PhysicalResidencyCounters,
        cache: crate::physical_runtime::cache::FrameCacheActivity,
    ) -> Self {
        Self {
            counters: staging.with_cache(cache),
            staged_pin_leases: staging.pin_leases(),
        }
    }
    pub const fn counters(self) -> PhysicalResidencyCounters {
        self.counters
    }
    pub const fn requires_inspection(self) -> bool {
        // Detached immutable cache images hold no media or writeback custody.
        self.staged_pin_leases > self.counters.active_loading_frames()
            || self.counters.dirty_frames() > 0
            || self.counters.active_writeback_claims() > 0
            || self.counters.active_speculative_frames(
                crate::physical_runtime::cache::staging::PhysicalSpeculativeWorkKind::WriteBehind,
            ) != 0
            || self.has_cancellable_work_residue()
    }

    pub const fn has_cancellable_work_residue(self) -> bool {
        self.counters.active_operation_bytes() > 0 || self.counters.active_loading_frames() > 0
    }
}
