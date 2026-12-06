//! Construct the cold source at its selected journal and checkpoint locations.
use super::*;

impl StoreColdSource {
    pub(crate) fn new(serving: Arc<ServingPhysicalRuntime>) -> Arc<Self> {
        Self::new_admitted(serving, None, None, RelationalStorePlacement::Branched)
    }
    pub(crate) fn new_for_request(
        serving: Arc<ServingPhysicalRuntime>,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Arc<Self>, worth_execution::WorkCeilingDenial> {
        Self::for_placement(serving, request, RelationalStorePlacement::Branched)
    }

    pub(crate) fn for_placement(
        serving: Arc<ServingPhysicalRuntime>,
        request: &ExecutionRequest<'_, '_>,
        placement: RelationalStorePlacement,
    ) -> Result<Arc<Self>, worth_execution::WorkCeilingDenial> {
        let layout = std::alloc::Layout::new::<[usize; 2]>()
            .extend(std::alloc::Layout::new::<Self>())
            .expect("fixed Source allocation layout fits")
            .0
            .pad_to_align();
        let memory = request.reserve_retained_memory(layout.size() as u64)?;
        Ok(Self::new_admitted(serving, memory, None, placement))
    }
    fn new_admitted(
        serving: Arc<ServingPhysicalRuntime>,
        memory: Option<worth_execution::ExecutionMemoryReservation>,
        observer: Option<
            Box<dyn Fn(PatchStreamPosition, RelationalStoreColdReadCounters) + Send + Sync>,
        >,
        placement: RelationalStorePlacement,
    ) -> Arc<Self> {
        Arc::new_cyclic(|weak_self| Self {
            placement,
            weak_self: weak_self.clone(),
            members: RwLock::new(Default::default()),
            custody: Default::default(),
            member_reads: AtomicU64::new(0),
            region_member_reads: AtomicU64::new(0),
            commit_reads: AtomicU64::new(0),
            #[cfg(test)]
            canonical_journal_positions: std::sync::Mutex::new(Vec::new()),
            commit_read_observer: observer,
            #[cfg(debug_assertions)]
            physical_owner_label: Some(crate::physical_owner_labels::register::<Self>(&serving)),
            serving: Some(serving),
            _allocation_memory: memory,
        })
    }
    #[cfg(feature = "certification-test-authority")]
    pub(crate) fn new_with_commit_read_observer(
        serving: Arc<ServingPhysicalRuntime>,
        observer: impl Fn(PatchStreamPosition, RelationalStoreColdReadCounters) + Send + Sync + 'static,
    ) -> Arc<Self> {
        Self::new_admitted(
            serving,
            None,
            Some(Box::new(observer)),
            RelationalStorePlacement::Branched,
        )
    }
    #[cfg(feature = "certification-test-authority")]
    pub(crate) fn new_with_owned_observer_for_request(
        serving: Arc<ServingPhysicalRuntime>,
        observer: Box<dyn Fn(PatchStreamPosition, RelationalStoreColdReadCounters) + Send + Sync>,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Arc<Self>, worth_execution::WorkCeilingDenial> {
        let layout = std::alloc::Layout::new::<[usize; 2]>()
            .extend(std::alloc::Layout::new::<Self>())
            .expect("fixed Source allocation layout fits")
            .0
            .pad_to_align();
        let memory = request.reserve_retained_memory(layout.size() as u64)?;
        Ok(Self::new_admitted(
            serving,
            memory,
            Some(observer),
            RelationalStorePlacement::Branched,
        ))
    }
}
