//! A commit whose frames the residency pool cannot hold dirty until the next
//! checkpoint is published per commit instead of WAL-first: it completes, the
//! Home keeps committing, checkpoints and closes cleanly, and a reopen reads
//! every commit.
use super::{append, completed, issue_key, open, payload, payload_of, prepare_batch_with_key};
use crate::media_case::with_world_serving;
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::PhysicalMutationPreparationSuccess;
use worth_store_application::StoreCommitDurability;

/// The canonical residency policy's dirty-frame ceiling.
const DIRTY_FRAME_CEILING: usize = 1024;

/// The canonical record page.
const PAGE_BYTES: usize = 16 << 10;

/// Extent records whose payload alone fills as many pages as the ceiling.
const LARGE_RECORDS: usize = 4;
const LARGE_RECORD_BYTES: usize = DIRTY_FRAME_CEILING * PAGE_BYTES / LARGE_RECORDS;

#[test]
fn a_commit_larger_than_the_dirty_frame_ceiling_completes_and_the_home_closes_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("dirty-frame-ceiling");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let durability = StoreCommitDurability::StrictFullSync;
    let home = open(&location, durability, true, &execution);
    let (first, large, last) = with_world_serving(&home, |serving| {
        let first = append(serving, [1; 32], &payload(1, 96)).persisted_records()[0];
        let large_record = payload(2, LARGE_RECORD_BYTES);
        let batch = vec![large_record.as_slice(); LARGE_RECORDS];
        let prepared = prepare_batch_with_key(serving, issue_key(serving, [2; 32]), &batch);
        let PhysicalMutationPreparationSuccess::Prepared(prepared) = prepared else {
            panic!("a fresh append prepares");
        };
        let large = completed(prepared.execute()).persisted_records().to_vec();
        assert_eq!(large.len(), LARGE_RECORDS);
        let last = append(serving, [3; 32], &payload(3, 96)).persisted_records()[0];
        (first, large, last)
    });
    home.home.checkpoint(&execution).expect("Home checkpoint");
    crate::durable_run::world::close(home, &execution);
    let home = open(&location, durability, false, &execution);
    with_world_serving(&home, |serving| {
        assert_eq!(payload_of(serving, first), Some(payload(1, 96)));
        for record in large {
            assert!(payload_of(serving, record) == Some(payload(2, LARGE_RECORD_BYTES)));
        }
        assert_eq!(payload_of(serving, last), Some(payload(3, 96)));
    });
    crate::durable_run::world::close(home, &execution);
}
