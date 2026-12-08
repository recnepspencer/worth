//! Eight concurrent `StrictFullSync` writers per cohort share one WAL member
//! and one full flush; entries of one journal chain across the cohort in
//! FIFO order; every acknowledged entry survives a process crash. A lone
//! bundle leads its own cohort and pays exactly its own flush.
use super::super::open;
use super::{full_syncs, journal, one_cohort, payload, publish, Writer};
use crate::media_case::with_world_serving;
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::OrderedJournalPublished;
use worth_store_application::{AchievedDurability, StoreCommitDurability};

const WRITERS: usize = 8;
const COHORTS: usize = 4;
const JOURNALS: usize = 3;

/// Cohort `round`'s writers: writer `w` appends to journal `w % JOURNALS`
/// at that journal's next position in queue order, so one journal's
/// entries chain inside the cohort.
fn cohort(heads: &mut [u64; JOURNALS]) -> Vec<Writer> {
    (0..WRITERS)
        .map(|writer| {
            let journal = writer % JOURNALS;
            heads[journal] += 1;
            Writer {
                journal,
                position: heads[journal],
                variant: 0,
            }
        })
        .collect()
}

#[test]
fn eight_concurrent_strict_writers_share_one_full_flush_per_cohort_and_survive_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("group-commit-coalescing");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let mut heads = [0_u64; JOURNALS];
    {
        let home = open(
            &location,
            StoreCommitDurability::StrictFullSync,
            true,
            &execution,
        );
        home.home.checkpoint(&execution).expect("Home checkpoint");
        with_world_serving(&home, |serving| {
            let before = full_syncs(serving);
            for _ in 0..COHORTS {
                let writers = cohort(&mut heads);
                for (writer, answer) in writers.iter().zip(one_cohort(serving, &writers)) {
                    let published = answer.unwrap_or_else(|f| panic!("{writer:?}: {f:?}"));
                    assert_eq!(
                        published.achieved_durability(),
                        Some(AchievedDurability::PowerLossDurable),
                        "{writer:?}"
                    );
                    let [(name, OrderedJournalPublished::Committed(entry))] = published.entries()
                    else {
                        panic!("{writer:?}: one committed receipt");
                    };
                    assert_eq!(*name, journal(writer.journal));
                    assert_eq!(entry.position(), writer.position);
                }
            }
            let flushes = full_syncs(serving) - before;
            assert_eq!(
                flushes, COHORTS as u64,
                "each cohort of {WRITERS} is one WAL member with one full flush"
            );
            assert!(flushes * 3 <= (WRITERS * COHORTS) as u64);
        });
        // A process crash: the OS keeps every written WAL byte.
        drop(home);
    }
    let home = open(
        &location,
        StoreCommitDurability::StrictFullSync,
        false,
        &execution,
    );
    with_world_serving(&home, |serving| {
        for (index, head) in heads.iter().enumerate() {
            let access = serving.ordered_journal(journal(index)).unwrap();
            assert_eq!(access.head().unwrap().map(|e| e.position()), Some(*head));
            for position in 1..=*head {
                let read = access.read(position, 1 << 20).unwrap();
                assert_eq!(
                    read.bytes(),
                    payload(index, position, 0),
                    "{index}:{position}"
                );
            }
        }
    });
    crate::durable_run::world::close(home, &execution);
}

#[test]
fn an_uncontended_bundle_leads_its_own_cohort_with_exactly_one_full_flush() {
    let dir = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = open(
        &dir.path().join("group-commit-lone"),
        StoreCommitDurability::StrictFullSync,
        true,
        &execution,
    );
    home.home.checkpoint(&execution).expect("Home checkpoint");
    with_world_serving(&home, |serving| {
        for position in 1..=3 {
            let before = full_syncs(serving);
            let published = publish(serving, 0, position, payload(0, position, 0), 30_000)
                .unwrap_or_else(|failure| panic!("{position}: {failure:?}"));
            assert_eq!(full_syncs(serving) - before, 1, "{position}");
            assert_eq!(
                published.achieved_durability(),
                Some(AchievedDurability::PowerLossDurable)
            );
            assert_eq!(serving.queued_group_commit_bundles(), 0);
        }
    });
    crate::durable_run::world::close(home, &execution);
}
