//! WAL custody of an abandoned checkpoint's staging ledger.
use std::{fs, num::NonZeroU64};

use sha2::{Digest, Sha256};
use worth_store_physical_backend::MediaOperationRole;

use super::Home;
use crate::physical_runtime::{
    AnchoredRecordMember, AnchoredRecordName, AnchoredRecordStagingReclamation,
    PhysicalMutationDeadline, PhysicalOpenMode, PhysicalStore, StoreCommitDurability,
};

#[test]
fn staged_ledger_is_fully_synced_and_recovers_without_publishing_staging_roots() {
    let home = Home::new();
    let commit = StoreCommitDurability::CheckpointSync {
        interval: NonZeroU64::new(4096).unwrap(),
    };
    let (media, request) = home.admit_with_commit(commit);
    let writer = PhysicalStore::open_or_recover(media, request, PhysicalOpenMode::CreateNew)
        .unwrap()
        .runtime;
    let catalog = home.path().join("families/records/bootstrap.catalog");
    let selected = fs::read(&catalog).unwrap();
    let target = AnchoredRecordName::new("home.checkpoint").unwrap();
    let deadline = PhysicalMutationDeadline::after_milliseconds(30_000).unwrap();
    {
        let records = writer.anchored_records().unwrap();
        let mut staging = records
            .begin_staging(target, 0, home.placement, deadline)
            .unwrap();
        for seeds in [1..=2, 3..=5] {
            let members = seeds
                .map(|seed| {
                    let bytes = vec![seed; 1024];
                    AnchoredRecordMember::New {
                        key: Sha256::digest(&bytes).into(),
                        bytes,
                    }
                })
                .collect();
            let full_syncs = || {
                writer
                    .media_counters()
                    .completed_operations_for(MediaOperationRole::SynchronizeFileState)
            };
            let before = full_syncs();
            staging.stage_batch(&records, members, None).unwrap();
            assert!(
                full_syncs() > before,
                "the batch's ledger advance flushes the WAL"
            );
        }
    }
    assert_eq!(fs::read(&catalog).unwrap(), selected);
    assert!(writer.committed_backlog_bytes() > 0);
    drop(writer.abort());
    assert_eq!(fs::read(&catalog).unwrap(), selected);

    let (media, request) = home.admit_with_commit(commit);
    let opened =
        PhysicalStore::open_or_recover(media, request, PhysicalOpenMode::OpenExisting).unwrap();
    assert!(opened.report.replayed_wal_frames > 0);
    let records = opened.runtime.anchored_records().unwrap();
    assert!(records.read(target, 1 << 20).unwrap().is_none());
    assert_eq!(
        records
            .reclaim_abandoned_staging(home.placement, deadline)
            .unwrap(),
        AnchoredRecordStagingReclamation::Released { records: 7 }
    );
}
