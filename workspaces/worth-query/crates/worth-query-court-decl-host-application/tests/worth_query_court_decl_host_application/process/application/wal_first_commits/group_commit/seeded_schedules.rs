//! Run seeded arrival orders through the actual journal publication door and
//! export observed FIFO receipts and media barriers for Quint and Lean.
use std::num::NonZeroU64;
use std::path::Path;

use serde_json::{json, Value};
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::{OrderedJournalBundleFailure, OrderedJournalPublished};
use worth_store_application::{AchievedDurability, StoreCommitDurability};

use super::{full_syncs, journal, one_mixed_cohort, Writer};
use crate::media_case::with_world_serving;

const SEEDS: u64 = 256;

#[test]
fn seeded_fifo_schedules_match_the_anchor_and_durability_oracle() {
    let directory = tempfile::tempdir().unwrap();
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = super::super::open(
        directory.path(),
        StoreCommitDurability::CheckpointSync {
            interval: NonZeroU64::MAX,
        },
        true,
        &execution,
    );
    home.home.checkpoint(&execution).unwrap();
    let trace_dir = std::env::var_os("WORTH_DST_TRACE_DIR").map(std::path::PathBuf::from);
    let mut heads = [0, 0];
    with_world_serving(&home, |serving| {
        for seed in 0..SEEDS {
            let order = arrivals(seed);
            let writers = order
                .iter()
                .map(|&id| {
                    let journal = usize::from(id == 2);
                    Writer {
                        journal,
                        position: heads[journal] + 1,
                        variant: (seed as u8).wrapping_add(id as u8),
                    }
                })
                .collect::<Vec<_>>();
            let before = full_syncs(serving);
            let results = one_mixed_cohort(serving, &writers, |index| order[index] == 1);
            let syncs = full_syncs(serving) - before;
            let mut answers = ["pending"; 3];
            let mut published = Vec::new();
            for ((id, writer), result) in order.iter().copied().zip(&writers).zip(results) {
                let journal = serving.ordered_journal(journal(writer.journal)).unwrap();
                answers[id] = match result {
                    Ok(result) => {
                        let [(_, OrderedJournalPublished::Committed(entry))] = result.entries()
                        else {
                            panic!("seed {seed}: expected one new commit");
                        };
                        published.push((entry.record().ordinal(), id));
                        let observed = journal.read(writer.position, 96).unwrap();
                        assert_eq!(observed.bytes(), writer.bytes(), "seed {seed}");
                        match result.achieved_durability() {
                            Some(AchievedDurability::PowerLossDurable) => "full",
                            Some(AchievedDurability::ProcessCrashDurable) => "written",
                            other => panic!("seed {seed}: unexpected durability {other:?}"),
                        }
                    }
                    Err(OrderedJournalBundleFailure::Journal {
                        journal: _,
                        failure,
                    }) => {
                        assert!(matches!(failure, worth_store::physical_runtime::OrderedJournalPublicationFailure::PositionConflict(_)), "seed {seed}: {failure:?}");
                        "conflict"
                    }
                    Err(other) => panic!("seed {seed}: unexpected refusal {other:?}"),
                };
            }
            published.sort_unstable();
            let winners: Vec<usize> = published.into_iter().map(|(_, id)| id).collect();

            let (expected_winners, expected_answers, expected_syncs) = reference(&order);
            assert_eq!(winners, expected_winners, "seed {seed}");
            assert_eq!(answers, expected_answers, "seed {seed}");
            assert_eq!(syncs, expected_syncs, "seed {seed}");
            for id in winners.iter().copied() {
                heads[usize::from(id == 2)] += 1;
            }
            if let Some(path) = &trace_dir {
                write_trace(path, seed, &order, answers, syncs, &winners);
            }
            if seed % 64 == 63 {
                super::super::physical_checkpoint(serving, (seed / 64 + 160) as u8);
            }
        }
    });
    crate::durable_run::world::close(home, &execution);
}

fn arrivals(seed: u64) -> Vec<usize> {
    // SplitMix64 gives stable schedules independent of the host's thread timing.
    let mut choice = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    choice = (choice ^ (choice >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    choice = (choice ^ (choice >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    choice ^= choice >> 31;
    let mut ids: Vec<_> = (0..3)
        .filter(|id| (choice % 7 + 1) & (1 << id) != 0)
        .collect();
    let count = ids.len();
    ids.rotate_left((choice >> 32) as usize % count);
    if choice & (1 << 8) != 0 {
        ids.reverse();
    }
    ids
}

fn reference(order: &[usize]) -> (Vec<usize>, [&'static str; 3], u64) {
    let contest_winner = order.iter().copied().find(|id| *id != 2);
    let full = contest_winner == Some(1);
    let mut answers = ["pending"; 3];
    let mut winners = Vec::new();
    for id in order.iter().copied() {
        if id == 2 || Some(id) == contest_winner {
            winners.push(id);
            answers[id] = if full { "full" } else { "written" };
        } else {
            answers[id] = "conflict";
        }
    }
    (winners, answers, u64::from(full))
}

fn write_trace(
    dir: &Path,
    seed: u64,
    order: &[usize],
    answers: [&str; 3],
    syncs: u64,
    winners: &[usize],
) {
    std::fs::create_dir_all(dir).unwrap();
    let bigint = |n: u64| json!({"#bigint": n.to_string()});
    let mut states: Vec<Value> = vec![json!({
        "event": "init", "id": bigint(0),
        "answers": ["pending", "pending", "pending"], "fullSyncs": bigint(0), "winners": [],
    })];
    for &id in order {
        states.push(json!({
            "event": "queued", "id": bigint(id as u64),
            "answers": [], "fullSyncs": bigint(0), "winners": [],
        }));
    }
    states.push(json!({
        "event": "settled", "id": bigint(0), "answers": answers, "fullSyncs": bigint(syncs),
        "winners": winners.iter().map(|&id| bigint(id as u64)).collect::<Vec<_>>(),
    }));
    let itf = json!({"#meta": {"format": "ITF"}, "vars": ["event", "id", "answers", "fullSyncs", "winners"], "states": states});
    std::fs::write(dir.join(format!("{seed:03}.itf.json")), itf.to_string()).unwrap();
}
