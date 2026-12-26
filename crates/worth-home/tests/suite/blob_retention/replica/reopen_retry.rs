//! Regression test: retrying `Replica::apply` after `open_manifest` fails must
//! still reopen the durably checkpointed root instead of publishing the old pending root.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use worth_home::{ForkNote, HomeConfig, Replica};
use worth_relational::DurabilityPolicy;
use worth_store::{
    AchievedDurability, Error as StoreError, Media, MediaCounterObserver, MediaOp, RamDisk,
    RamMedia, ReplicaConfig, SharedCachePool, StorageBudgetEnvelope, StoreSource, SyncStrength,
};

use super::super::*;
use super::{binding, DEPLOYMENT, HOME};

struct FailOneSlotReadAfterManifest {
    inner: RamMedia,
    armed: AtomicBool,
    manifest_seen: AtomicBool,
    slot_reads_after_fault: AtomicU64,
}

impl Media for FailOneSlotReadAfterManifest {
    fn lock(&self) -> Result<worth_store::WriterLease, StoreError> {
        self.inner.lock()
    }
    fn exclude_readers(
        &self,
        name: &str,
    ) -> Result<Option<worth_store::ReaderExclusion>, StoreError> {
        self.inner.exclude_readers(name)
    }
    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, StoreError> {
        if name == "pages/slots.dat" && self.manifest_seen.load(Ordering::SeqCst) {
            if self.armed.swap(false, Ordering::SeqCst) {
                return Err(StoreError::Media {
                    op: MediaOp::Read,
                    name: name.to_owned(),
                    kind: std::io::ErrorKind::Other,
                    detail: "transient open_manifest read failure".to_owned(),
                });
            }
            self.slot_reads_after_fault.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.read_range(name, offset, len)
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), StoreError> {
        self.inner.write_at(name, offset, bytes)
    }
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, StoreError> {
        self.inner.append(name, bytes)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, StoreError> {
        self.inner.sync(name, strength)
    }
    fn sync_namespace(&self, dir: &str) -> Result<(), StoreError> {
        self.inner.sync_namespace(dir)
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        self.inner.atomic_replace(name, bytes)?;
        if name == "manifest" && self.armed.load(Ordering::SeqCst) {
            self.manifest_seen.store(true, Ordering::SeqCst);
        }
        Ok(())
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), StoreError> {
        self.inner.truncate(name, len)
    }
    fn remove(&self, name: &str) -> Result<(), StoreError> {
        self.inner.remove(name)
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, StoreError> {
        self.inner.list(dir)
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, StoreError> {
        self.inner.stat(name)
    }
    fn observer(&self) -> MediaCounterObserver {
        self.inner.observer()
    }
}

#[test]
fn replica_apply_retry_after_open_manifest_failure_still_reopens_checkpointed_root() {
    let source = open(&RamDisk::new(), schema(), &clock());
    admit(&source, principal(1), SCOPE, &[Ability::Read]);
    // Create enough branches so the checkpoint manifest spills past one 4 KiB
    // cache shard (64 KiB / 16 shards = 1 page/shard), forcing `open_manifest`
    // to read evicted manifest overflow chunks from `pages/slots.dat`.
    for _ in 0..800 {
        let _ = source
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
    }
    let (mut cursor, base) = source.replica_base(binding(), DEPLOYMENT).unwrap();
    let base_pt = base.point();

    let env = StorageBudgetEnvelope::new(64 << 10, 32 << 10, 16 << 10, 1 << 20).unwrap();
    let replica_disk = RamDisk::new();
    let media = Arc::new(FailOneSlotReadAfterManifest {
        inner: RamMedia::new(&replica_disk),
        armed: AtomicBool::new(false),
        manifest_seen: AtomicBool::new(false),
        slot_reads_after_fault: AtomicU64::new(0),
    });
    let r = Replica::open(
        StoreSource::Shared(Arc::clone(&media) as Arc<dyn Media>),
        schema(),
        HomeConfig::new(HOME, clock())
            .cache_pool(SharedCachePool::new(env))
            .replica(ReplicaConfig::new().checkpoint_every_records(1)),
        DEPLOYMENT,
        binding(),
    )
    .unwrap();
    r.receive(&base.into_bytes(), [0; 32]).unwrap();
    r.apply().unwrap();
    cursor.resume(base_pt).unwrap();

    source
        .act(MAIN, |tx| {
            let row = tx.create(NODE, 0, SCOPE)?;
            tx.put(row, LABEL, vec![Value::Int(7)])?;
            Ok(())
        })
        .unwrap();
    let delta = source.replica_extension(&mut cursor).unwrap().unwrap();
    let end = delta.point();
    r.receive(&delta.into_bytes(), [1; 32]).unwrap();

    // Arm one-shot failure on `pages/slots.dat` read after checkpoint manifest swap.
    media.armed.store(true, Ordering::SeqCst);
    assert!(
        r.apply().is_err(),
        "open_manifest failure must abort apply without publishing"
    );
    assert_eq!(r.status().unwrap().applied, Some(base_pt));
    assert!(
        r.resume().is_err(),
        "pending reopen must still block resume"
    );

    // Retry must still run `open_manifest` on the durably checkpointed root.
    r.apply().unwrap();
    assert_eq!(r.status().unwrap().applied, Some(end));
    assert!(
        media.slot_reads_after_fault.load(Ordering::SeqCst) >= 1,
        "retry of apply() must still execute open_manifest on the checkpointed root"
    );
}
