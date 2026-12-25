//! The first failed write or sync fuses the store until it reopens.
//!
//! After a failed sync the device may have dropped the written pages
//! while marking them clean, so a later sync of the same file reports
//! success over bytes that are gone. [`ForgetfulMedia`] models exactly
//! that: nothing the store does afterwards may count those bytes durable.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use worth_store::{
    AchievedDurability, Durability, Error, Media, MediaCounterObserver, MediaOp, RamDisk, RamMedia,
    Store, SyncStrength,
};

use crate::suite::blob_disk::{is_lease_log, is_segment};
use crate::{config, open_ram, Landing, ScriptedMedia};

const SLOTS: &str = "pages/slots.dat";

/// Media whose next sync of the page slots, once armed, fails the way a
/// device that dropped the written pages fails: the bytes written since
/// the last sync are lost (the slots read back zeroed), and every later
/// sync reports success.
struct ForgetfulMedia {
    inner: RamMedia,
    unsynced: Mutex<Vec<(u64, usize)>>,
    armed: Arc<AtomicBool>,
}

impl Media for ForgetfulMedia {
    fn lock(&self) -> Result<worth_store::WriterLease, Error> {
        self.inner.lock()
    }
    fn exclude_readers(&self, name: &str) -> Result<Option<worth_store::ReaderExclusion>, Error> {
        self.inner.exclude_readers(name)
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.inner.read_range(name, offset, len)
    }
    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        if name == SLOTS {
            self.unsynced.lock().unwrap().push((offset, bytes.len()));
        }
        self.inner.write_at(name, offset, bytes)
    }
    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        self.inner.append(name, bytes)
    }
    fn sync(&self, name: &str, strength: SyncStrength) -> Result<AchievedDurability, Error> {
        if name == SLOTS && self.armed.swap(false, Ordering::SeqCst) {
            for (offset, len) in self.unsynced.lock().unwrap().drain(..) {
                self.inner.write_at(name, offset, &vec![0; len])?;
            }
            self.inner.sync(name, strength)?;
            return Err(Error::Media {
                op: MediaOp::Sync,
                name: name.to_owned(),
                kind: io::ErrorKind::Other,
                detail: "writeback failed".to_owned(),
            });
        }
        if name == SLOTS {
            self.unsynced.lock().unwrap().clear();
        }
        self.inner.sync(name, strength)
    }
    fn sync_namespace(&self, dir: &str) -> Result<(), Error> {
        self.inner.sync_namespace(dir)
    }
    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.inner.atomic_replace(name, bytes)
    }
    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.inner.truncate(name, len)
    }
    fn remove(&self, name: &str) -> Result<(), Error> {
        self.inner.remove(name)
    }
    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        self.inner.list(dir)
    }
    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.inner.stat(name)
    }
    fn observer(&self) -> MediaCounterObserver {
        self.inner.observer()
    }
}

/// A checkpoint's slots sync fails and the device drops the pages it
/// wrote. The store refuses every later checkpoint (one would find nothing
/// dirty, sync successfully and publish an index naming the lost pages),
/// and the reopened store finds the last published roots intact.
#[test]
fn a_checkpoint_after_a_failed_slots_sync_never_publishes_pages_the_device_lost() {
    let disk = RamDisk::new();
    let armed = Arc::new(AtomicBool::new(false));
    let media = ForgetfulMedia {
        inner: RamMedia::new(&disk),
        unsynced: Mutex::default(),
        armed: armed.clone(),
    };
    let (store, _) = Store::open(media, config(1)).unwrap();
    let kept = store.pages().write(b"kept", &[]).unwrap();
    store.checkpoint(&[kept], store.last_lsn()).unwrap();
    let lost = store.pages().write(&[9; 500], &[kept]).unwrap();
    armed.store(true, Ordering::SeqCst);
    assert!(matches!(
        store.checkpoint(&[lost], store.last_lsn()),
        Err(Error::Media { .. })
    ));
    assert!(!armed.load(Ordering::SeqCst), "the slots sync failed");
    assert!(matches!(
        store.checkpoint(&[lost], store.last_lsn()),
        Err(Error::Poisoned)
    ));
    drop(store);

    disk.crash();
    let (store, recovery) = open_ram(&disk, config(1));
    assert_eq!(recovery.roots(), [kept]);
    for root in recovery.roots() {
        assert_eq!(&*store.pages().read(*root).unwrap(), b"kept");
    }
}

/// A writer whose abort a fused store refuses leaves its lease detached:
/// listed as staged, never attached to a writer that no longer exists.
#[test]
fn an_abort_a_fused_store_refuses_leaves_the_lease_detached() {
    let disk = RamDisk::new();
    let armed = Arc::new(AtomicBool::new(false));
    let media = ForgetfulMedia {
        inner: RamMedia::new(&disk),
        unsynced: Mutex::default(),
        armed: armed.clone(),
    };
    let (store, _) = Store::open(media, config(1)).unwrap();
    let mut writer = store.blobs().writer().unwrap();
    writer.push(&[3; 100]).unwrap();
    let lease = writer.lease();
    let page = store.pages().write(b"page", &[]).unwrap();
    armed.store(true, Ordering::SeqCst);
    assert!(store.checkpoint(&[page], store.last_lsn()).is_err());
    assert_eq!(writer.abort(), Err(Error::Poisoned));
    assert_eq!(store.blobs().staged_leases(), [lease]);
}

/// A full segment sync that reaches only ordering fails the commit and
/// fuses the store: no later sync may count the segment durable.
#[test]
fn a_segment_sync_short_of_power_loss_durability_fuses_the_store() {
    let disk = RamDisk::new();
    let weak = Arc::new(AtomicBool::new(false));
    let media = ScriptedMedia::new(RamMedia::new(&disk)).weakening_syncs(weak.clone());
    let (store, _) = Store::open(media, config(1)).unwrap();
    weak.store(true, Ordering::SeqCst);
    assert!(matches!(
        store.blobs().put(&[5; 1000]),
        Err(Error::FullSyncUnavailable { .. })
    ));
    weak.store(false, Ordering::SeqCst);
    assert_eq!(store.blobs().put(&[6; 1000]), Err(Error::Poisoned));
}

/// A page index replace fails after its rename landed: its directory sync
/// may have dropped entries a later sync of the same directory would
/// report durable, so the next checkpoint refuses instead of retrying, and
/// the reopened store finds the last published roots.
#[test]
fn a_page_index_replace_failing_after_it_landed_fuses_the_store() {
    let disk = RamDisk::new();
    let armed = Arc::new(AtomicBool::new(false));
    let fail = armed.clone();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, landing| {
        let index = op == MediaOp::AtomicReplace && name.starts_with("pages/index-");
        if index && landing == Landing::After && fail.swap(false, Ordering::SeqCst) {
            return Err(Error::Media {
                op,
                name: name.to_owned(),
                kind: io::ErrorKind::Other,
                detail: "directory sync failed".to_owned(),
            });
        }
        Ok(())
    });
    let (store, _) = Store::open(media, config(1)).unwrap();
    let kept = store.pages().write(b"kept", &[]).unwrap();
    store.checkpoint(&[kept], store.last_lsn()).unwrap();
    let next = store.pages().write(b"next", &[kept]).unwrap();
    armed.store(true, Ordering::SeqCst);
    assert!(matches!(
        store.checkpoint(&[next], store.last_lsn()),
        Err(Error::Media { .. })
    ));
    assert_eq!(
        store.checkpoint(&[next], store.last_lsn()).err(),
        Some(Error::Poisoned)
    );
    drop(store);

    let (store, recovery) = open_ram(&disk, config(1));
    assert_eq!(recovery.roots(), [kept]);
    assert_eq!(&*store.pages().read(kept).unwrap(), b"kept");
}

/// A crash any operation reports, a read or a remove whose failure the
/// caller drops included, fuses the store: operations that never reach the
/// media refuse from then on.
#[test]
fn a_crash_reported_by_a_read_or_a_dropped_remove_fuses_the_store() {
    let stops: [(MediaOp, fn(&str) -> bool); 2] =
        [(MediaOp::Read, is_segment), (MediaOp::Remove, is_lease_log)];
    for (op, matches) in stops {
        let disk = RamDisk::new();
        let media =
            ScriptedMedia::new(RamMedia::new(&disk)).stopping_at_named(op, matches, 1, None);
        let batched = config(1).with_blob_batch_bytes(64 << 10);
        let (store, _) = Store::open(media, batched).unwrap();
        let mut writer = store.blobs().writer().unwrap();
        writer.push(&[4; 100 << 10]).unwrap();
        let blob = writer.commit();
        if op == MediaOp::Read {
            assert_eq!(
                store.blobs().read_all(blob.unwrap()).err(),
                Some(Error::Crashed)
            );
        } else {
            assert!(blob.is_ok(), "the commit drops a failed log removal");
        }
        assert_eq!(
            store.commit(b"x", Durability::MemoryOnly, ()).err(),
            Some(Error::Crashed),
            "{op:?}"
        );
        assert_eq!(store.blobs().writer().err(), Some(Error::Crashed), "{op:?}");
    }
}

/// A clean image opens with its epoch unpublished. A media panic while the
/// first write publishes it takes the reservation with it, so the store
/// fuses: no later write may run as an epoch the manifest never named.
#[test]
fn a_panic_while_reserving_a_deferred_epoch_fuses_the_store() {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use worth_store::StoreSource;
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    let one = store.commit(b"one", Durability::StrictFullSync, ());
    one.unwrap().durable().unwrap();
    drop(store);
    let armed = Arc::new(AtomicBool::new(true));
    let trip = armed.clone();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        let reserving = (op, name, at) == (MediaOp::AtomicReplace, "manifest", Landing::Before);
        if reserving && trip.swap(false, Ordering::SeqCst) {
            panic!("interrupted reservation");
        }
        Ok(())
    });
    let source = StoreSource::Shared(Arc::new(media));
    let (store, ()) =
        Store::open_admitted(source, config(1), |_, _, _| Ok::<_, Error>(())).unwrap();
    let epoch = store.epoch();
    assert!(!store.epoch_reserved());
    let commit = |bytes: &[u8]| store.commit(bytes, Durability::StrictFullSync, ());
    assert!(catch_unwind(AssertUnwindSafe(|| commit(b"two"))).is_err());
    assert!(!armed.load(Ordering::SeqCst));
    assert_eq!(commit(b"three").err(), Some(Error::Poisoned));
    assert_eq!(store.blobs().writer().err(), Some(Error::Poisoned));
    drop(store);
    let (store, recovered) = open_ram(&disk, config(1));
    assert_eq!(recovered.records().len(), 1);
    assert!(store.epoch() >= epoch);
}
