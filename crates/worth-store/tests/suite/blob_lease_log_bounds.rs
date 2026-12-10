//! Lease logs stay bounded: a log carries 32 bytes per chunk id plus 13 per
//! flushed batch, committed and aborted uploads delete theirs, an expired
//! lease's log is reaped on open, and a log a failed write left unknown is
//! rewritten whole by the next flush instead of growing garbage.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use worth_store::{Error, MediaOp, RamDisk, RamMedia, Store, StoreConfig};

use crate::suite::blob_disk::lease_logs;
use crate::{config, open_ram, Landing, ScriptedMedia, Seed};

const CHUNK: usize = 64 << 10;

/// The header, then one refs frame of `per_batch` ids for each of `batches`.
fn log_len(batches: u64, per_batch: u64) -> u64 {
    29 + batches * (13 + 32 * per_batch)
}

fn per_chunk(ttl: u32) -> StoreConfig {
    config(1)
        .with_blob_batch_bytes(CHUNK)
        .with_lease_ttl_epochs(ttl)
}

#[test]
fn a_lease_log_grows_by_its_chunk_ids_and_nothing_else() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1).with_blob_batch_bytes(4 * CHUNK));
    let mut writer = store.blobs().writer().unwrap();
    assert!(
        lease_logs(&disk).is_empty(),
        "nothing is logged before a flush"
    );
    for batch in 1..=5 {
        writer.push(&Seed::new(batch).bytes(4 * CHUNK)).unwrap();
        assert_eq!(lease_logs(&disk), [log_len(batch, 4)]);
    }
    writer.commit().unwrap();
    assert!(lease_logs(&disk).is_empty());
}

#[test]
fn committed_aborted_and_expired_leases_leave_no_log_behind() {
    let disk = RamDisk::new();
    {
        let (store, _) = open_ram(&disk, per_chunk(1));
        for upload in 0..30_u64 {
            let mut writer = store.blobs().writer().unwrap();
            writer
                .push(&Seed::new(upload).bytes(3 * CHUNK + 100))
                .unwrap();
            match upload % 3 {
                0 => drop(writer.commit().unwrap()),
                1 => writer.abort().unwrap(),
                _ => drop(writer),
            }
        }
        assert_eq!(
            lease_logs(&disk),
            vec![log_len(3, 1); 10],
            "only the ten staged leases keep a log"
        );
        store.checkpoint(&[], store.last_lsn()).unwrap();
        assert_eq!(lease_logs(&disk).len(), 10);
    }
    let (store, _) = open_ram(&disk, per_chunk(1));
    assert_eq!(
        store.blobs().staged_leases().len(),
        10,
        "one epoch on: still young"
    );
    drop(store);
    let (store, _) = open_ram(&disk, per_chunk(1));
    assert!(
        store.blobs().staged_leases().is_empty(),
        "two epochs on: reaped"
    );
    assert!(lease_logs(&disk).is_empty());
}

/// The second batch's log append fails: the log may now hold a partial
/// frame, so the next flush replaces it whole, and a reopen finds every
/// flushed chunk.
#[test]
fn a_failed_log_append_is_healed_by_a_whole_rewrite() {
    let disk = RamDisk::new();
    let failed = Arc::new(AtomicBool::new(false));
    let armed = failed.clone();
    let appends = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, landing| {
        let lease_append = op == MediaOp::Append && name.starts_with("blobs/leases/");
        if lease_append && landing == Landing::After && appends.fetch_add(1, Ordering::SeqCst) == 1
        {
            armed.store(true, Ordering::SeqCst);
            return Err(Error::Crashed);
        }
        Ok(())
    });
    let bytes = Seed::new(40).bytes(4 * CHUNK);
    let lease = {
        let (store, _) = Store::open(media, per_chunk(9)).unwrap();
        let mut writer = store.blobs().writer().unwrap();
        writer.push(&bytes[..CHUNK]).unwrap();
        assert!(writer.push(&bytes[CHUNK..2 * CHUNK]).is_err());
        assert!(failed.load(Ordering::SeqCst));
        assert_eq!(
            lease_logs(&disk),
            [log_len(2, 1)],
            "the failed frame landed"
        );
        writer.push(&bytes[2 * CHUNK..]).unwrap();
        assert_eq!(lease_logs(&disk), [log_len(1, 3) + log_len(1, 1) - 29]);
        writer.lease()
    };
    disk.crash();
    let (store, _) = open_ram(&disk, per_chunk(9));
    let writer = store.blobs().resume(lease).unwrap();
    assert_eq!(writer.durable_len(), 4 * CHUNK as u64);
    assert_eq!(writer.commit().unwrap(), store.blobs().put(&bytes).unwrap());
}
