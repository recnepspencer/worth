//! A cohort's members report exactly the durability their one shared WAL
//! barrier reached. Under `CheckpointSync` a cohort is one WAL group: either
//! it is the interval's fully flushed group and every member reports power
//! loss durability, or it was only written and every member reports process
//! crash durability. No member claims a flush its cohort did not perform.
use super::super::open;
use super::{full_syncs, one_cohort, Writer};
use crate::media_case::with_world_serving;
use std::num::NonZeroU64;
use worth_execution::ExecutionRequest;
use worth_store_application::{AchievedDurability, StoreCommitDurability};

#[test]
fn every_cohort_member_reports_the_durability_of_its_one_shared_barrier() {
    let dir = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let durability = StoreCommitDurability::CheckpointSync {
        interval: NonZeroU64::new(2).unwrap(),
    };
    let home = open(
        &dir.path().join("group-commit-cadence"),
        durability,
        true,
        &execution,
    );
    home.home.checkpoint(&execution).expect("Home checkpoint");
    with_world_serving(&home, |serving| {
        let mut heads = [0_u64; 3];
        let mut flushed_cohorts = Vec::new();
        for round in 0..4 {
            let writers: Vec<Writer> = (0..3)
                .map(|journal| {
                    heads[journal] += 1;
                    Writer {
                        journal,
                        position: heads[journal],
                        variant: 0,
                    }
                })
                .collect();
            let before = full_syncs(serving);
            let achieved: Vec<_> = one_cohort(serving, &writers)
                .into_iter()
                .map(|answer| answer.unwrap().achieved_durability().unwrap())
                .collect();
            let flushes = full_syncs(serving) - before;
            assert!(
                achieved.iter().all(|a| *a == achieved[0]),
                "round {round}: one shared barrier, one durability: {achieved:?}"
            );
            let expected = match flushes {
                1 => AchievedDurability::PowerLossDurable,
                0 => AchievedDurability::ProcessCrashDurable,
                other => panic!("round {round}: one cohort flushes at most once, saw {other}"),
            };
            assert_eq!(achieved[0], expected, "round {round}");
            flushed_cohorts.push(flushes == 1);
        }
        assert!(
            flushed_cohorts.windows(2).all(|pair| pair[0] != pair[1]),
            "every second WAL group is fully flushed: {flushed_cohorts:?}"
        );
    });
    crate::durable_run::world::close(home, &execution);
}
