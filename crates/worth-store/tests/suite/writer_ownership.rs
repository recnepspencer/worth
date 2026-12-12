//! One live writer per media handle, including callers sharing an Arc.

use std::sync::Arc;

use worth_store::{
    Commit, Durability, Error, FsMedia, Media, RamDisk, RamMedia, Store, StoreSource,
};

use crate::{config, scratch_dir, ScriptedMedia};

fn one_writer(media: Arc<dyn Media>) {
    let (first, _) = Store::open_shared(media.clone(), config(1)).unwrap();
    let Commit::Pending(pending) = first
        .commit(b"first", Durability::CheckpointSync, ())
        .unwrap()
    else {
        panic!("written only");
    };
    // A second writer could otherwise publish a newer epoch and receipt
    // that this first writer's late promotion would overwrite.
    assert!(matches!(
        Store::open_shared(media.clone(), config(1)),
        Err(Error::WriterLocked)
    ));
    let proof = first.make_durable(pending).unwrap();
    drop(first);

    let refused = Store::open_admitted(StoreSource::Shared(media.clone()), config(1), |_, _, _| {
        assert!(matches!(
            Store::open_shared(media.clone(), config(1)),
            Err(Error::WriterLocked)
        ));
        Err::<(), _>(Error::Poisoned)
    });
    assert!(matches!(refused, Err(Error::Poisoned)));
    let (next, recovery) = Store::open_shared(media, config(1)).unwrap();
    assert_eq!(next.epoch().get(), proof.stamp().epoch().get() + 1);
    assert_eq!(recovery.records()[0].stamp(), proof.stamp());
}

#[test]
fn shared_ram_media_excludes_overlapping_opens() {
    one_writer(Arc::new(RamMedia::new(&RamDisk::new())));
}

#[test]
fn shared_fs_media_excludes_overlapping_opens() {
    one_writer(Arc::new(
        FsMedia::open(scratch_dir("shared-writer")).unwrap(),
    ));
}

#[test]
fn a_media_wrapper_preserves_writer_exclusion() {
    one_writer(Arc::new(ScriptedMedia::new(RamMedia::new(&RamDisk::new()))));
}

#[test]
fn writable_handles_retain_the_lease_but_observers_do_not() {
    let media = Arc::new(RamMedia::new(&RamDisk::new()));
    let observer = media.observer();
    let (store, _) = Store::open_shared(media.clone(), config(1)).unwrap();
    let pages = store.pages().clone();
    drop(store);
    assert!(matches!(
        Store::open_shared(media.clone(), config(1)),
        Err(Error::WriterLocked)
    ));
    drop(pages);
    let before = observer.snapshot();
    let _reopened = Store::open_shared(media, config(1)).unwrap();
    assert_eq!(observer.snapshot().since(&before).atomic_replaces, 1);
}
