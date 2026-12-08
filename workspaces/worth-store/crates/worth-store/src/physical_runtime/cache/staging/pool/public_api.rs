use super::*;

impl FrameStaging {
    pub fn open(
        store: StableStoreIdentity,
        limits: PhysicalResidencyLimits,
    ) -> Result<Self, PhysicalResidencyDenial> {
        let frame_count = limits.frame_entries() as usize;
        let minimum_metadata =
            frame_table::FrameTable::minimum_accounted_metadata_bytes(frame_count)
                .and_then(|bytes| bytes.checked_add(std::mem::size_of::<PoolState>()))
                .ok_or(PhysicalResidencyDenial::MetadataBudgetExceeded)? as u64;
        if minimum_metadata > limits.metadata_bytes() {
            return Err(PhysicalResidencyDenial::MetadataBudgetExceeded);
        }
        let frames = frame_table::FrameTable::open(frame_count)?;
        let metadata = frames
            .accounted_metadata_bytes()
            .and_then(|bytes| bytes.checked_add(std::mem::size_of::<PoolState>()))
            .ok_or(PhysicalResidencyDenial::MetadataBudgetExceeded)? as u64;
        if metadata > limits.metadata_bytes() {
            return Err(PhysicalResidencyDenial::MetadataBudgetExceeded);
        }
        let incarnation = PhysicalResidencyIncarnation::next()
            .ok_or(PhysicalResidencyDenial::AllocationFailed)?;
        let allocation_recorder = super::super::PhysicalResidencyAllocationEventRecorder::new();
        let cache = Arc::new(
            crate::physical_runtime::cache::PhysicalFrameCache::with_pin_limits(
                usize::try_from(limits.resident_bytes()).unwrap_or(usize::MAX),
                limits.pinned_frames(),
                limits.pin_leases(),
            ),
        );
        let cache_budget = Arc::clone(&cache.budget);
        Ok(Self {
            inner: Arc::new(PoolInner {
                store,
                incarnation,
                limits,
                cache,
                final_allocation_evidence: Arc::new(std::sync::OnceLock::new()),
                state: Mutex::new(PoolState {
                    frames,
                    accounting: PhysicalResidencyAccounting::new(
                        minimum_metadata,
                        metadata,
                        allocation_recorder,
                        cache_budget,
                    ),
                    loading_frames: 0,
                    next_resident_generation: PhysicalResidentFrameGeneration::FIRST,
                    active_candidate_publications: 0,
                    recovery_operation_bytes_ceiling: None,
                    dirty_generation: PhysicalDirtyGeneration::GENESIS,
                    accepting: true,
                    closed: false,
                }),
            }),
        })
    }

    pub(in crate::physical_runtime) fn frame_cache(
        &self,
    ) -> &Arc<crate::physical_runtime::cache::PhysicalFrameCache> {
        &self.inner.cache
    }

    pub fn store_identity(&self) -> StableStoreIdentity {
        self.inner.store
    }

    pub fn incarnation(&self) -> PhysicalResidencyIncarnation {
        self.inner.incarnation
    }

    pub fn allocation_events(&self) -> PhysicalResidencyAllocationEventObserver {
        PhysicalResidencyAllocationEventObserver::new(
            &self.inner,
            &self.inner.final_allocation_evidence,
        )
    }

    /// Invalidates clean validation when the owning Store lifecycle generation changes.
    pub fn invalidate_integrity_validation_for_runtime_transition(&self) {
        let mut state = self.inner.lock();
        state.invalidate_all_integrity_validation();
    }

    /// Verifies that `allocation` is live authority from this exact pool
    /// incarnation without reserving residency or exposing its scope.
    ///
    /// Adapters should call this before performing their own allocation or
    /// recording an attempted governed operation. Every pool admission still
    /// validates the grant again at the actual allocation boundary.
    pub fn validate_operation_allocation(
        &self,
        allocation: &OperationAllocationGrant,
    ) -> Result<(), PhysicalResidencyDenial> {
        self.allocation_scope(allocation).map(|_| ())
    }

    #[cfg(any(test, feature = "certification-test-authority"))]
    pub fn materialize_dirty_candidate<F>(
        &self,
        allocation: &ForegroundWriteAllocationGrant,
        key: PhysicalFrameKey,
        fill: F,
    ) -> Result<DirtyPhysicalFrame, PhysicalResidencyDenial>
    where
        F: FnOnce(&mut [u8]),
    {
        self.allocation_scope(allocation)?;
        self.inner
            .validate_key(key)
            .map_err(|reason| self.inner.record_denial(reason))?;
        let candidate = PhysicalCandidateFrameKey::fragment(key);
        let mut batch = self.reserve_candidate_frames(allocation, &[candidate])?;
        batch.reserve_next(candidate)?.materialize(fill)
    }

    #[cfg(any(test, feature = "certification-test-authority"))]
    pub(in crate::physical_runtime) fn stage_in_place_replacement(
        &self,
        allocation: &ForegroundWriteAllocationGrant,
        key: PhysicalFrameKey,
        fill: impl FnOnce(&mut [u8]),
    ) -> Result<DirtyPhysicalFrame, PhysicalResidencyDenial> {
        self.inner.validate_key(key)?;
        let allocation_use =
            allocation.reserve_use(&self.inner, u64::from(key.coordinate().length()))?;
        let scope = allocation_use.scope();
        let candidate = PhysicalCandidateFrameKey::fragment(key);
        self.inner.reserve_candidate_with_origin(
            scope,
            candidate,
            FrameOrigin::DirtyReplacement,
        )?;
        PhysicalCandidateFrameReservation {
            owner: Arc::clone(&self.inner),
            candidate,
            scope,
            armed: true,
        }
        .materialize(fill)
    }

    #[cfg(any(test, feature = "certification-test-authority"))]
    pub fn reserve_candidate_frames<'grant>(
        &self,
        allocation: &'grant ForegroundWriteAllocationGrant,
        keys: &[PhysicalCandidateFrameKey],
    ) -> Result<PhysicalCandidateBatchReservation<'grant>, PhysicalResidencyDenial> {
        self.allocation_scope(allocation)?;
        let candidate_count = std::num::NonZeroUsize::new(keys.len()).ok_or_else(|| {
            self.inner
                .record_denial(PhysicalResidencyDenial::EmptyCandidateBatch)
        })?;
        self.begin_candidate_batch(allocation, candidate_count)?
            .reserve(keys)
    }

    pub fn begin_candidate_batch<'grant>(
        &self,
        allocation: &'grant ForegroundWriteAllocationGrant,
        candidate_count: std::num::NonZeroUsize,
    ) -> Result<PhysicalCandidateBatchAdmission<'grant>, PhysicalResidencyDenial> {
        self.allocation_scope(allocation)?;
        let allocation_bytes = Self::candidate_batch_operation_bytes(candidate_count)
            .ok_or_else(|| {
                self.inner
                    .record_denial(PhysicalResidencyDenial::AllocationFailed)
            })?
            .get();
        self.inner.validate_candidate_projection_start()?;
        let allocation_use = allocation.reserve_use(&self.inner, allocation_bytes)?;
        Ok(PhysicalCandidateBatchAdmission {
            owner: Arc::clone(&self.inner),
            allocation_use,
            candidate_count,
        })
    }

    pub fn candidate_batch_operation_bytes(
        candidate_count: std::num::NonZeroUsize,
    ) -> Option<std::num::NonZeroU64> {
        super::candidate_admission::candidate_batch_operation_bytes(candidate_count)
    }

    pub fn begin_operation(
        &self,
        scope: PhysicalOperationAllocationScope,
        bytes: std::num::NonZeroU64,
    ) -> Result<OperationAllocationGrant, PhysicalResidencyDenial> {
        self.inner.reserve_operation(scope, bytes)?;
        Ok(OperationAllocationGrant {
            armed: true,
            owner: Arc::clone(&self.inner),
            scope,
            bytes: bytes.get(),
            active_use_bytes: std::sync::atomic::AtomicU64::new(0),
        })
    }

    /// Atomically narrows the aggregate Recovery operation-byte ceiling.
    ///
    /// A larger ceiling cannot widen an earlier restriction. A ceiling below
    /// live Recovery grants is denied without changing the existing limit.
    /// This ceiling is additional to the native scope, global and headroom limits.
    #[cfg(test)]
    pub fn restrict_recovery_operation_bytes(
        &self,
        ceiling: u64,
    ) -> Result<(), PhysicalResidencyDenial> {
        self.inner.restrict_recovery_operation_bytes(ceiling)
    }

    pub fn claim_writeback(
        &self,
        allocation: ForegroundWriteAllocationGrant,
        key: PhysicalFrameKey,
    ) -> Result<PhysicalWritebackClaim, PhysicalResidencyDenial> {
        self.inner.claim_writeback(allocation, key)
    }

    pub fn counters(&self) -> PhysicalResidencyCounters {
        self.inner.counters()
    }

    /// Frames the pool can still hold dirty and pinned: the bound on how many
    /// more frames a WAL-first commit may stage before checkpoint writeback.
    pub fn dirty_frame_headroom(&self) -> u32 {
        let state = self.inner.lock();
        self.inner
            .limits
            .dirty_frames()
            .saturating_sub(state.accounting.dirty_frames())
            .min(self.inner.cache.budget.pins.headroom())
    }

    /// The pool's dirty-frame ceiling.
    pub fn dirty_frame_limit(&self) -> u32 {
        self.inner.limits.dirty_frames()
    }

    /// The pool's resident-byte ceiling, which WAL-first commits' dirty
    /// frames share with every other resident frame.
    pub fn resident_byte_limit(&self) -> u64 {
        self.inner.limits.resident_bytes()
    }

    pub fn close(&self) -> PhysicalResidencyShutdown {
        let mut state = self.inner.lock();
        if !state.closed {
            state.accepting = false;
            state.invalidate_all_integrity_validation();
            self.inner.cache.close();
            state.closed = true;
        }
        PhysicalResidencyShutdown::new(state.accounting.snapshot(), self.inner.cache.activity())
    }

    pub(super) fn allocation_scope(
        &self,
        allocation: &OperationAllocationGrant,
    ) -> Result<PhysicalOperationAllocationScope, PhysicalResidencyDenial> {
        allocation.scope_for(&self.inner)
    }
}
