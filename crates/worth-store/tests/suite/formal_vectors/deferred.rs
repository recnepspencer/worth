//! A deferred reader, its first write and a lost first append, as the
//! sealed-receipt model and `DoubleCrashRecoveryTrace` replay them.

use std::sync::Arc;

use worth_store::StoreSource;

use super::*;

/// The store's reported epoch (the epoch a deferred reader will run as),
/// checked against the manifest: published once reserved, the next one
/// before. `synced` is the end a power loss keeps: a strict receipt's LSN,
/// a checkpoint's or a recovery's end; a memory append does not move it.
fn observation(disk: &RamDisk, store: &Store, op: &'static str, at: [u64; 2]) -> Observed {
    let [receipts, synced] = at;
    let manifest = disk.contents("manifest").unwrap();
    let published = u64::from(u32::from_le_bytes(manifest[24..28].try_into().unwrap()));
    let epoch = u64::from(store.epoch().get());
    let unreserved = u64::from(!store.epoch_reserved());
    assert_eq!(epoch, published + unreserved, "{op}");
    Observed {
        op,
        epoch,
        lsn: store.last_lsn().get(),
        receipts,
        cut: u64::from_le_bytes(manifest[28..36].try_into().unwrap()),
        covered: u64::from_le_bytes(manifest[36..44].try_into().unwrap()),
        synced,
        readable: synced,
        refused: false,
    }
}

/// Power loss, then an open that must defer: nothing written, nothing
/// reserved, the checkpointed root and no record to replay.
fn read(disk: &RamDisk) -> Store {
    disk.crash();
    let source = StoreSource::Shared(Arc::new(RamMedia::new(disk)));
    let (store, _) = Store::open_admitted(source, config(1), |_, roots, records| {
        assert_eq!((roots.len(), records.len()), (1, 0));
        Ok::<_, Error>(())
    })
    .unwrap();
    assert!(!store.epoch_reserved());
    assert_eq!(store.media_counters().write_bytes, 0);
    store
}

#[test]
fn a_deferred_writer_never_reissues_a_lost_stamp() {
    let disk = RamDisk::new();
    let (mut store, _) = open_ram(&disk, config(1));
    let mut trace = vec![observation(&disk, &store, "open", [0, 0])];
    let (mut receipts, mut synced) = (0, 0);
    for op in ["strict", "seal", "read", "read", "memory", "read", "strict"] {
        match op {
            "seal" => {
                let root = store.pages().write(b"root", &[]).unwrap();
                store.checkpoint(&[root], store.last_lsn()).unwrap();
                synced = store.last_lsn().get();
            }
            "read" => {
                drop(store);
                store = read(&disk);
                synced = store.last_lsn().get();
            }
            _ => {
                let tier = if op == "memory" {
                    Durability::MemoryOnly
                } else {
                    Durability::StrictFullSync
                };
                let commit = store.commit(b"record", tier, ()).unwrap();
                assert!(store.epoch_reserved());
                assert_eq!(commit.stamp().epoch(), store.epoch());
                assert_eq!(commit.lsn(), store.last_lsn());
                if let Some(durable) = commit.durable() {
                    (receipts, synced) = (receipts + 1, durable.lsn().get());
                }
            }
        }
        trace.push(observation(&disk, &store, op, [receipts, synced]));
    }
    let rows: Vec<_> = trace
        .iter()
        .filter(|seen| seen.op != "open" && seen.op != "seal")
        .flat_map(|seen| [seen.epoch, seen.lsn])
        .collect();
    assert_eq!(rows, lean_vector(RECEIPT, "deferredVector"));
    super::super::quint_traces::same_as_committed(
        "deferred.itf.json",
        include_str!("../../../../../proofs/quint/store/deferred.itf.json"),
        &itf(&trace),
    );
}
