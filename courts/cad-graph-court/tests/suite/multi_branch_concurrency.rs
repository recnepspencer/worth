//! Main and four forks prepare and commit concurrently, round after round,
//! each on its own thread: no commit on one branch ever forces a retry on
//! another, the same history derives bit-identical commit ids in every run,
//! and merging back is structural — disjoint work merges by itself and the
//! one concurrent edit of a shared face is surfaced, never overwritten.

use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Barrier};
use std::thread;

use super::unbounded_work;
use cad_graph_court::{body, clock, config, face_box, reader, schema, Body, BOUNDS, TAG};
use worth_exec::ExecutionRequestPolicy;
use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{CommitId, EntityId, SchemaAspectId};
use worth_relational::{DurabilityPolicy, Error, Resolutions, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

const FORKS: usize = 4;
const ROUNDS: usize = 8;

/// What one run of the scenario produced.
pub(super) struct Run {
    pub(super) heads: Vec<CommitId>,
    pub(super) refused: usize,
    pub(super) contested: Vec<(EntityId, SchemaAspectId)>,
    pub(super) merged: CommitId,
}

/// Branch `at` edits shared face `at`; the last fork also edits main's
/// face once, which is the one edit a merge must surface.
fn edit(
    tx: &mut worth_relational::Tx,
    shared: &Body,
    at: usize,
    round: usize,
) -> Result<(), Error> {
    let face = shared.faces[at];
    tx.put(face, TAG, vec![Value::Int((at * 100 + round) as i64 - 250)])?;
    tx.put(face, BOUNDS, face_box(at as u64, round + at))?;
    if at == FORKS && round == 0 {
        tx.put(shared.faces[0], TAG, vec![Value::Int(-1)])?;
    }
    body(tx, 10 + (at * ROUNDS + round) as u64, 12).map(|_| ())
}

pub(super) fn run(policy: ExecutionRequestPolicy) -> Run {
    let clock = clock();
    let config = config(&clock)
        .birth_key(super::paired_key())
        .workers(policy);
    let home = Home::open(
        RamMedia::new(&RamDisk::new()),
        schema(Arc::new(AtomicUsize::new(0))),
        config,
    )
    .unwrap()
    .0;
    let shared = home
        .act(MAIN, |tx| {
            reader(tx)?;
            body(tx, 0, 2 * (FORKS + 1) * 2)
        })
        .unwrap()
        .0;
    let mut branches = vec![MAIN];
    // Unnamed forks share a counter. Give each concurrent writer the
    // same allocation partition in every run, regardless of scheduling.
    for at in 1..=FORKS {
        branches.push(
            home.fork(
                MAIN,
                DurabilityPolicy::PowerLossDurable,
                ForkNote::Name(format!("branch-{at}")),
            )
            .unwrap(),
        );
    }
    let mut refused = 0;
    for round in 0..ROUNDS {
        // Begin in a fixed order before racing the edits and commits.
        let prepared: Vec<_> = branches
            .iter()
            .map(|branch| home.begin(*branch, None).unwrap())
            .collect();
        let barrier = Barrier::new(prepared.len());
        refused += thread::scope(|scope| {
            let workers: Vec<_> = prepared
                .into_iter()
                .enumerate()
                .map(|(at, mut tx)| {
                    let (home, shared, barrier) = (&home, &shared, &barrier);
                    scope.spawn(move || {
                        barrier.wait();
                        edit(&mut tx, shared, at, round).unwrap();
                        usize::from(!home.commit(tx).is_committed())
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().unwrap())
                .sum::<usize>()
        });
    }
    let heads = branches
        .iter()
        .map(|branch| home.branch(*branch).unwrap().head())
        .collect();
    home.merge_branch(MAIN, branches[1], &MergeOptions::default(), None)
        .unwrap();
    let preview = home
        .preview_merge(
            MAIN,
            branches[FORKS],
            &Resolutions::new(),
            &unbounded_work(),
        )
        .unwrap();
    assert!(matches!(
        home.merge_branch(MAIN, branches[FORKS], &MergeOptions::default(), None),
        Err(Error::MergeConflicts { .. })
    ));
    let contested = preview
        .conflicts
        .iter()
        .map(|conflict| (conflict.entity(), conflict.aspect()))
        .collect();
    let merged = home.branch(MAIN).unwrap().head();
    let mut tx = home.begin(MAIN, None).unwrap();
    assert_eq!(
        tx.get(shared.faces[1], BOUNDS).unwrap(),
        Some(face_box(1, ROUNDS))
    );
    assert_eq!(
        tx.get(shared.faces[0], TAG).unwrap(),
        Some(vec![Value::Int(ROUNDS as i64 - 1 - 250)])
    );
    Run {
        heads,
        refused,
        contested,
        merged,
    }
}

pub(super) fn automatic(workers: usize) -> ExecutionRequestPolicy {
    ExecutionRequestPolicy::Automatic(NonZeroUsize::new(workers).unwrap())
}

#[test]
fn concurrent_branches_never_force_each_other_to_retry() {
    assert_eq!(run(automatic(2)).refused, 0);
}

#[test]
fn the_same_concurrent_history_derives_bit_identical_commit_ids() {
    let (first, second) = (run(automatic(2)), run(automatic(2)));
    assert_eq!(first.heads, second.heads);
    assert_eq!(first.merged, second.merged);
    assert_eq!(first.heads.len(), FORKS + 1);
    let distinct: BTreeSet<_> = first.heads.iter().collect();
    assert_eq!(distinct.len(), FORKS + 1);
}

#[test]
fn merging_back_takes_disjoint_work_and_surfaces_the_concurrent_edit() {
    let run = run(automatic(2));
    assert!(!run.contested.is_empty());
    let face = run.contested[0].0;
    assert!(run
        .contested
        .iter()
        .all(|(entity, aspect)| *entity == face && *aspect == TAG));
}
