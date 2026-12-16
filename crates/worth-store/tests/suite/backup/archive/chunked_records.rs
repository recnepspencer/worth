//! Records past one WAL frame archive as their whole original span and
//! verify through the chain like any other record.

use super::*;
use crate::suite::chunked_wal::{payload, MIB};

#[test]
fn a_continuous_archive_carries_chunked_records_through_verify_chain() {
    let source = RamDisk::new();
    let sink = RamDisk::new();
    let (store, _) = open_ram(&source, config(1));
    let receipt = start(&store, &mut archive(&sink), 128 << 20);
    Store::activate_archive(store.archive_control(), &receipt).unwrap();
    let records = [b"before".to_vec(), payload(20 * MIB, 8), b"after".to_vec()];
    for record in &records {
        let _ = store
            .commit(record, Durability::StrictFullSync, ())
            .unwrap()
            .durable()
            .unwrap();
    }
    let mut dst =
        BackupArchive::on_media(Arc::new(RamMedia::new(&sink)), DirectoryMode::ExistingOnly)
            .unwrap();
    let tip = step(&mut dst, &store, 3).unwrap().acknowledged.unwrap();
    assert_eq!(tip.through(), store.last_lsn().get());
    let chain = dst.verify_chain(tip, RecoveryLimits::default()).unwrap();
    let archived: Vec<&[u8]> = chain.records().iter().map(|r| r.payload()).collect();
    let wanted: Vec<&[u8]> = records.iter().map(Vec::as_slice).collect();
    assert_eq!(archived, wanted);
}
