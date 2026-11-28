//! Receiver-owned evidence about every closure-scoped installed-owner acquisition.
use super::WorthQueryRelationalSourceOwner;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
#[derive(Clone)]
pub struct ReadLockProbeForTest {
    owner: WorthQueryRelationalSourceOwner,
    count: Arc<AtomicU64>,
    _observation:
        Arc<worth_relational::facade::change_source::RelationalRuntimeLockObservationForTest>,
}
impl WorthQueryRelationalSourceOwner {
    pub fn read_lock_probe_for_test(&self) -> ReadLockProbeForTest {
        let count = Arc::new(AtomicU64::new(0));
        let observed = Arc::clone(&count);
        let observation = self
            .source
            .observe_runtime_locks_for_test(move || {
                observed.fetch_add(1, Ordering::Relaxed);
            })
            .expect("one probe owns the source lock observation");
        ReadLockProbeForTest {
            owner: self.clone(),
            count,
            _observation: Arc::new(observation),
        }
    }
}
impl ReadLockProbeForTest {
    pub fn is_locked_for_test(&self) -> bool {
        self.owner.lock_is_held_for_test()
    }
    pub fn acquisitions_for_test(&self) -> u64 {
        self.count.load(Ordering::Relaxed)
    }
    pub fn with_owner_borrow_for_test<T>(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        read: impl FnOnce() -> T,
    ) -> T {
        self.owner.with_runtime(request, |_| read())
    }
}

impl ReadLockProbeForTest {
    pub fn retain_snapshot_for_test(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> worth_relational::facade::snapshots::SnapshotHandle {
        self.owner.with_runtime(request, |runtime| {
            let (_, basis) = runtime
                .observe_branch(&runtime.main_branch_identity())
                .unwrap();
            runtime
                .snapshots()
                .snapshot_for_observation(&basis.observation())
                .unwrap()
        })
    }
    pub fn release_snapshot_for_test(
        &self,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    ) {
        self.owner.release_query_snapshot(snapshot);
    }
    pub fn count_bridge_lock_for_test(&self, request: &worth_execution::ExecutionRequest<'_, '_>) {
        let basis = self.owner.with_runtime(request, |runtime| {
            runtime
                .observe_branch(&runtime.main_branch_identity())
                .unwrap()
                .1
        });
        // Deliberately use a cloned Bridge source, rather than a Query door.
        let source = self.owner.bridge_source();
        let _head = source.bind_branch_head_basis_for_bridge(&basis).unwrap();
    }
}
