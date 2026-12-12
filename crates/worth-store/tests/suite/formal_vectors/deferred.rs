//! A crash loses the first memory append. Reusing its LSN requires a new epoch.
use super::*;
use std::sync::Arc;
use worth_store::StoreSource;

fn observation(disk: &RamDisk, store: &Store, op: &'static str, receipts: u64) -> Observed {
    let manifest = disk.contents("manifest").unwrap();
    let epoch = u64::from(u32::from_le_bytes(manifest[24..28].try_into().unwrap()));
    assert_eq!(epoch, u64::from(store.epoch().get()));
    Observed {
        op,
        epoch,
        lsn: store.last_lsn().get(),
        receipts,
        cut: u64::from_le_bytes(manifest[28..36].try_into().unwrap()),
        covered: u64::from_le_bytes(manifest[36..44].try_into().unwrap()),
        synced: store.durable_lsn(),
        readable: store.durable_lsn(),
        refused: false,
    }
}

#[test]
fn a_deferred_writer_never_reissues_a_lost_stamp() {
    let disk = RamDisk::new();
    let (mut store, _) = open_ram(&disk, config(1));
    let mut trace = vec![observation(&disk, &store, "open", 0)];
    let mut receipts = 0;
    for op in ["strict", "seal", "read", "read", "memory", "read", "strict"] {
        match op {
            "seal" => {
                let root = store.pages().write(b"root", &[]).unwrap();
                store.checkpoint(&[root], store.last_lsn()).unwrap();
            }
            "read" => {
                drop(store);
                disk.crash();
                store = Store::open_admitted(
                    StoreSource::Shared(Arc::new(RamMedia::new(&disk))),
                    config(1),
                    |_, roots, records| {
                        assert_eq!(roots.len(), 1);
                        assert!(records.is_empty());
                        Ok::<_, Error>(())
                    },
                )
                .unwrap()
                .0;
                assert!(!store.epoch_reserved());
                assert_eq!(store.media_counters().write_bytes, 0);
            }
            _ => {
                let tier = if op == "memory" {
                    Durability::MemoryOnly
                } else {
                    Durability::StrictFullSync
                };
                let commit = store
                    .commit(if op == "memory" { b"lost" } else { b"kept" }, tier, ())
                    .unwrap();
                assert_eq!(commit.stamp().epoch(), store.epoch());
                assert_eq!(commit.lsn(), store.last_lsn());
                receipts += u64::from(commit.durable().is_some());
            }
        }
        trace.push(observation(&disk, &store, op, receipts));
    }
    let rows: Vec<_> = trace
        .iter()
        .filter(|s| s.op != "open" && s.op != "seal")
        .flat_map(|s| [s.epoch, s.lsn])
        .collect();
    assert_eq!(rows, lean_vector(RECEIPT, "deferredVector"));
    super::super::quint_traces::same_as_committed(
        "deferred.itf.json",
        include_str!("../../../../../proofs/quint/store/deferred.itf.json"),
        &itf(&trace),
    );
}
