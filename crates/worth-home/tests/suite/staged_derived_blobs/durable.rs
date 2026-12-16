//! An admitted commit stores its derived blob durably before the record
//! naming it, reads it back after a cold reopen, and keeps it through a
//! reclaim while the row references it.
use std::sync::Arc;

use worth_home::Home;
use worth_relational::{Error, MAIN};
use worth_store::{RamDisk, ReclaimLimits};

use super::{blob_of, derived, name, open, schema};
use crate::suite::fixture::{clock, config, LABEL, LENGTH};
use crate::suite::gates::{spawn, Gate, Gated, GatedMedia};

#[test]
fn a_power_loss_before_the_record_is_synced_keeps_the_blob_and_loses_the_row() {
    let (disk, gate) = (RamDisk::new(), Arc::new(Gate::default()));
    let media = GatedMedia::new(&disk, Gated::WalSync, &gate);
    let home = Home::open_shared(media.clone(), schema(), config(&clock()))
        .unwrap()
        .0;
    home.act(MAIN, |tx| Ok(name(tx, "before"))).unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    let node = name(&mut tx, "interrupted");
    gate.arm();
    let owner = home.clone();
    let committing = spawn(move || owner.commit(tx));
    gate.await_parked();
    // Parked at the sync of its record: the blob it names is already stored.
    assert!(home.blobs().contains(blob_of("interrupted")).unwrap());
    media.power_loss(&disk);
    gate.release();
    assert!(!committing.finish("interrupted commit").is_committed());
    drop((home, media));
    let home = open(&disk, &clock());
    let blobs = home.blobs();
    assert_eq!(
        blobs.read_all(blob_of("interrupted")).unwrap(),
        derived("interrupted")
    );
    let mut tx = home.begin(MAIN, None).unwrap();
    assert!(matches!(
        tx.get(node, LABEL),
        Err(Error::UnknownEntity(lost)) if lost == node
    ));
    // Nothing references it: once checkpointed, a reclaim takes it.
    home.checkpoint().unwrap();
    home.reclaim_blobs(ReclaimLimits::UNBOUNDED).unwrap();
    assert!(!blobs.contains(blob_of("interrupted")).unwrap());
    assert!(blobs.contains(blob_of("before")).unwrap());
}

#[test]
fn an_admitted_blob_reads_back_after_a_cold_reopen_and_outlives_a_reclaim() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, &time);
    let node = home.act(MAIN, |tx| Ok(name(tx, "kept"))).unwrap().0;
    let mut tx = home.begin(MAIN, None).unwrap();
    let row = tx.get(node, LENGTH).unwrap().unwrap();
    let kept = worth_value::InlineBytes::try_new(derived("kept")).unwrap();
    assert_eq!(row[0], worth_value::Value::Bytes(kept));
    let id = blob_of("kept");
    drop(tx);
    home.close().unwrap();
    drop(home);
    let home = open(&disk, &time);
    home.checkpoint().unwrap();
    home.reclaim_blobs(ReclaimLimits::UNBOUNDED).unwrap();
    assert_eq!(home.blobs().read_all(id).unwrap(), derived("kept"));
}
