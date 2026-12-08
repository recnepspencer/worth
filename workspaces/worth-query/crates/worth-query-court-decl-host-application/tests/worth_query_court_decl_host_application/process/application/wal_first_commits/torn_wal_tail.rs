//! A crash that tears the WAL frame being appended after N acknowledged
//! WAL-first commits recovers exactly those N commits. None of them was
//! checkpointed, so recovery rebuilds them from the WAL alone: reopen keeps
//! the verified prefix, truncates the torn frame, and the Home commits on top.
use super::{active_segment, append, open, payload, payload_of};
use crate::media_case::with_world_serving;
use std::path::Path;
use worth_execution::ExecutionRequest;
use worth_store_application::StoreCommitDurability;

fn length(path: &Path) -> u64 {
    std::fs::metadata(path).unwrap().len()
}

#[test]
fn a_torn_wal_tail_after_acknowledged_commits_recovers_exactly_the_durable_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("torn-wal-tail");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let durability = StoreCommitDurability::StrictFullSync;
    let (acknowledged, torn) = {
        let home = open(&location, durability, true, &execution);
        home.home.checkpoint(&execution).expect("Home checkpoint");
        let (acknowledged, segment, prefix, end, torn) = with_world_serving(&home, |serving| {
            let acknowledged = (1..=5u8)
                .map(|step| {
                    let completed = append(serving, [step; 32], &payload(step, 160));
                    (step, completed.persisted_records()[0])
                })
                .collect::<Vec<_>>();
            let segment = active_segment(&location);
            let prefix = length(&segment);
            let torn = append(serving, [0x70; 32], &payload(0x70, 160)).persisted_records()[0];
            assert_eq!(
                active_segment(&location),
                segment,
                "the torn frame shares the segment"
            );
            let end = length(&segment);
            assert!(end > prefix, "the last commit appended a WAL frame");
            (acknowledged, segment, prefix, end, torn)
        });
        drop(home);
        // The crash interrupted the last append: half of its frame reached
        // the file.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&segment)
            .unwrap()
            .set_len(prefix + (end - prefix) / 2)
            .unwrap();
        (acknowledged, torn)
    };
    let home = open(&location, durability, false, &execution);
    let next = with_world_serving(&home, |serving| {
        for (step, record) in &acknowledged {
            assert_eq!(
                payload_of(serving, *record),
                Some(payload(*step, 160)),
                "acknowledged commit {step} is in the durable prefix"
            );
        }
        assert_eq!(
            payload_of(serving, torn),
            None,
            "the torn commit is not recovered"
        );
        append(serving, [0x71; 32], &payload(0x71, 160)).persisted_records()[0]
    });
    crate::durable_run::world::close(home, &execution);
    let home = open(&location, durability, false, &execution);
    with_world_serving(&home, |serving| {
        for (step, record) in &acknowledged {
            assert_eq!(payload_of(serving, *record), Some(payload(*step, 160)));
        }
        assert_eq!(payload_of(serving, next), Some(payload(0x71, 160)));
    });
    crate::durable_run::world::close(home, &execution);
}
