//! One writer per branch: a branch whose commit is held mid-flight — in
//! its producers, in its own fsync, or behind a checkpoint's flush — holds
//! up no other branch, merges in opposite directions never deadlock, and a
//! deleted branch's lane is released. Every interleaving is forced with a
//! [`Gate`]; nothing sleeps.

use std::sync::Arc;

use worth_home::{ForkNote, Home, MergeOptions, ReplayActor};
use worth_id::{BranchId, EntityId};
use worth_relational::{DurabilityPolicy, Error, MAIN};
use worth_store::{RamDisk, RamMedia};

use super::fixture::{clock, config, on, open, schema};
use super::gates::{spawn, Gate, Gated, GatedMedia};

fn fork(home: &Home, durability: DurabilityPolicy) -> BranchId {
    home.fork(MAIN, durability, ForkNote::None).unwrap()
}

/// Labels `count` new nodes `{tag}-{n}` on `branch`, one commit each.
fn commit_many(home: &Home, branch: BranchId, tag: &str, count: usize) -> Vec<EntityId> {
    (0..count)
        .map(|n| on(home, branch, &format!("{tag}-{n}")))
        .collect()
}

fn holds(home: &Home, branch: BranchId, nodes: &[EntityId]) -> bool {
    let mut tx = home.begin(branch, None).unwrap();
    nodes.iter().all(|node| tx.exists(*node).unwrap())
}

/// A home on `disk` whose `gated` media operations pass `gate`.
fn gated_home(disk: &RamDisk, gated: Gated, gate: &Arc<Gate>) -> Home {
    let media = GatedMedia::new(disk, gated, gate);
    Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0
}

#[test]
fn seven_branches_commit_freely_while_another_branch_is_held_mid_commit() {
    let gate = Arc::new(Gate::default());
    let home = gated_home(&RamDisk::new(), Gated::WalSync, &gate);
    let slow = fork(&home, DurabilityPolicy::PowerLossDurable);
    let busy: Vec<_> = (0..7)
        .map(|_| fork(&home, DurabilityPolicy::MemoryOnly))
        .collect();
    let before = home.branch(slow).unwrap().head();
    gate.arm();
    let mut held = {
        let home = home.clone();
        spawn(move || on(&home, slow, "slow"))
    };
    // The slow commit now waits on its own fsync, holding its lane.
    gate.await_parked();
    let writers: Vec<_> = busy
        .iter()
        .map(|branch| {
            let (home, branch) = (home.clone(), *branch);
            spawn(move || (branch, commit_many(&home, branch, "busy", 24)))
        })
        .collect();
    for writer in writers {
        let (branch, nodes) = writer.finish("a free branch's commits");
        assert!(holds(&home, branch, &nodes));
    }
    assert!(!held.finished(), "the held commit cannot finish unreleased");
    assert_eq!(home.branch(slow).unwrap().head(), before);
    assert_eq!(home.branch_lanes(), 9, "main and eight branches");
    gate.release();
    let node = held.finish("the released commit");
    assert!(holds(&home, slow, &[node]));
}

#[test]
fn a_memory_only_branch_never_waits_for_another_branch_fsync() {
    let gate = Arc::new(Gate::default());
    let home = gated_home(&RamDisk::new(), Gated::WalSync, &gate);
    let durable = fork(&home, DurabilityPolicy::PowerLossDurable);
    let memory = fork(&home, DurabilityPolicy::MemoryOnly);
    let before = home.branch(durable).unwrap().head();
    gate.arm();
    let mut syncing = {
        let home = home.clone();
        spawn(move || on(&home, durable, "synced"))
    };
    gate.await_parked();
    let committed = {
        let home = home.clone();
        spawn(move || commit_many(&home, memory, "memory", 24))
    }
    .finish("memory-only commits behind a blocked fsync");
    assert!(holds(&home, memory, &committed));
    assert!(!syncing.finished(), "the fsync is still blocked");
    assert_eq!(
        home.branch(durable).unwrap().head(),
        before,
        "readers never see a durable commit before its fsync"
    );
    assert_eq!(home.unshown_deltas().unwrap(), 1);
    gate.release();
    let node = syncing.finish("the durable commit");
    assert!(holds(&home, durable, &[node]));
    assert_eq!(home.unshown_deltas().unwrap(), 0);
}

#[test]
fn branches_commit_through_a_checkpoint_paused_mid_flush_and_survive_a_crash() {
    let (disk, gate, clock) = (RamDisk::new(), Arc::new(Gate::default()), clock());
    let media = GatedMedia::new(&disk, Gated::PageWrite, &gate);
    let home = Home::open_shared(media, schema(), config(&clock))
        .unwrap()
        .0;
    let early = commit_many(&home, MAIN, "early", 3);
    let branches: Vec<_> = (0..3)
        .map(|_| fork(&home, DurabilityPolicy::PowerLossDurable))
        .collect();
    gate.arm();
    let mut checkpoint = {
        let home = home.clone();
        spawn(move || home.checkpoint())
    };
    gate.await_parked();
    let during: Vec<_> = branches
        .iter()
        .map(|branch| {
            let (home, branch) = (home.clone(), *branch);
            spawn(move || (branch, commit_many(&home, branch, "during", 12)))
        })
        .map(|writer| writer.finish("commits during a paused checkpoint"))
        .collect();
    assert!(!checkpoint.finished(), "the checkpoint is still paused");
    gate.release();
    checkpoint.finish("the released checkpoint").unwrap();
    // The live root the checkpoint installed still holds what landed while
    // it flushed.
    for (branch, nodes) in &during {
        assert!(holds(&home, *branch, nodes));
    }
    let late = commit_many(&home, branches[0], "late", 2);
    let heads: Vec<_> = branches
        .iter()
        .map(|branch| home.branch(*branch).unwrap().head())
        .collect();
    disk.crash();
    drop(home);
    let (reopened, report) = Home::open(RamMedia::new(&disk), schema(), config(&clock)).unwrap();
    assert!(report.from_checkpoint);
    assert!(holds(&reopened, MAIN, &early));
    for ((branch, nodes), head) in during.iter().zip(&heads) {
        assert!(holds(&reopened, *branch, nodes));
        assert_eq!(reopened.branch(*branch).unwrap().head(), *head);
    }
    assert!(holds(&reopened, branches[0], &late));
}

#[test]
fn a_crash_during_a_paused_checkpoint_loses_no_durable_commit() {
    let (disk, gate, clock) = (RamDisk::new(), Arc::new(Gate::default()), clock());
    let media = GatedMedia::new(&disk, Gated::PageWrite, &gate);
    let home = Home::open_shared(media.clone(), schema(), config(&clock))
        .unwrap()
        .0;
    let branch = fork(&home, DurabilityPolicy::PowerLossDurable);
    gate.arm();
    let checkpoint = {
        let home = home.clone();
        spawn(move || home.checkpoint())
    };
    gate.await_parked();
    let nodes = {
        let home = home.clone();
        spawn(move || commit_many(&home, branch, "durable", 6))
    }
    .finish("commits during a paused checkpoint");
    let head = home.branch(branch).unwrap().head();
    media.power_loss(&disk);
    gate.release();
    assert!(checkpoint.finish("the crashed checkpoint").is_err());
    drop(home);
    let reopened = open(&disk, schema(), &clock);
    assert!(holds(&reopened, branch, &nodes));
    assert_eq!(reopened.branch(branch).unwrap().head(), head);
}

/// Whether a merge that raced another ended as one of the typed outcomes
/// a race may leave: landed, or refused without effect.
fn settled(merged: Result<worth_home::Receipt, Error>) -> bool {
    matches!(
        merged,
        Ok(_) | Err(Error::HeadMoved { .. } | Error::Conflict(_))
    )
}

#[test]
fn merges_in_opposite_directions_never_deadlock() {
    let gate = Arc::new(Gate::default());
    let home = gated_home(&RamDisk::new(), Gated::WalSync, &gate);
    let a = fork(&home, DurabilityPolicy::PowerLossDurable);
    let b = fork(&home, DurabilityPolicy::PowerLossDurable);
    let merge = |into: BranchId, from: BranchId| {
        let home = home.clone();
        spawn(move || home.merge_branch(into, from, &MergeOptions::default(), None))
    };
    on(&home, a, "a");
    on(&home, b, "b");
    // The first merge parks in its fsync holding both lanes; the opposite
    // merge, sealed meanwhile, waits for both, never holding one.
    gate.arm();
    let forward = merge(a, b);
    gate.await_parked();
    let backward = merge(b, a);
    gate.release();
    forward.finish("merge b into a").unwrap();
    assert!(settled(backward.finish("merge a into b")));
    for round in 0..16 {
        on(&home, a, &format!("a{round}"));
        on(&home, b, &format!("b{round}"));
        let (forward, backward) = (merge(a, b), merge(b, a));
        assert!(settled(forward.finish("merge b into a")));
        assert!(settled(backward.finish("merge a into b")));
    }
}

#[test]
fn deleting_a_branch_releases_its_lane() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let branch = fork(&home, DurabilityPolicy::MemoryOnly);
    on(&home, branch, "kept");
    let lanes = home.branch_lanes();
    home.delete_branch(branch, None, worth_home::DeleteNote::None)
        .unwrap();
    assert_eq!(home.branch_lanes(), lanes - 1);
    assert!(matches!(
        home.act(branch, |_| Ok(())),
        Err(Error::UnknownBranch(gone)) if gone == branch
    ));
    assert_eq!(
        home.branch_lanes(),
        lanes - 1,
        "no lane for a deleted branch"
    );
}

#[test]
fn adopting_a_gesture_releases_its_lane() {
    let home = open(&RamDisk::new(), schema(), &clock());
    on(&home, MAIN, "base");
    let lanes = home.branch_lanes();
    for round in 0..4 {
        let gesture = home.begin_gesture(MAIN, None).unwrap();
        on(&home, gesture, &format!("stroke{round}"));
        home.adopt_gesture(gesture, ReplayActor::System, None)
            .unwrap();
        assert_eq!(home.branch_lanes(), lanes, "round {round}");
    }
}

#[test]
fn reverse_publication_then_undo_and_recovery_never_reuses_a_birth() {
    use super::fixture::{NODE, SCOPE};
    for checkpoint in [false, true] {
        let disk = RamDisk::new();
        let (first, second) = {
            let home = open(&disk, schema(), &clock());
            let mut a = home.begin(MAIN, None).unwrap();
            let mut b = home.begin(MAIN, None).unwrap();
            let first = a.create(NODE, 0, SCOPE).unwrap();
            let second = b.create(NODE, 0, SCOPE).unwrap();
            assert_ne!(first, second);
            home.commit(b).into_result().unwrap();
            home.commit(a).into_result().unwrap();
            assert!(holds(&home, MAIN, &[first, second]));
            home.undo(&home.branch_head(MAIN).unwrap(), None).unwrap();
            assert!(!holds(&home, MAIN, &[first]));
            if checkpoint {
                home.checkpoint().unwrap();
            }
            (first, second)
        };
        let home = open(&disk, schema(), &clock());
        let (next, _) = home.act(MAIN, |tx| tx.create(NODE, 0, SCOPE)).unwrap();
        assert_ne!(next, first);
        assert_ne!(next, second);
        assert!(holds(&home, MAIN, &[second, next]));
    }
}

#[test]
fn merged_fork_and_adopted_births_stay_distinct_across_crash_recovery() {
    use super::fixture::label;
    let expected = commit_many(&open(&RamDisk::new(), schema(), &clock()), MAIN, "same", 3);
    for checkpoint in [false, true] {
        let disk = RamDisk::new();
        let (first, second) = {
            let home = open(&disk, schema(), &clock());
            let side = home
                .fork(
                    MAIN,
                    DurabilityPolicy::PowerLossDurable,
                    ForkNote::Name("side".into()),
                )
                .unwrap();
            // Overlap the drafts and land in reverse reservation order.
            let mut a = home.begin(MAIN, None).unwrap();
            let mut b = home.begin(side, None).unwrap();
            let first = label(&mut a, "same-0", 1);
            let second = label(&mut b, "same-1", 1);
            assert_ne!(first, second);
            home.commit(b).into_result().unwrap();
            home.commit(a).into_result().unwrap();
            home.merge_branch(MAIN, side, &MergeOptions::default(), None)
                .unwrap();
            assert!(holds(&home, MAIN, &[first, second]));
            if checkpoint {
                home.checkpoint().unwrap();
            }
            (first, second)
        };
        disk.crash();
        let third = {
            let home = open(&disk, schema(), &clock());
            let gesture = home.begin_gesture(MAIN, None).unwrap();
            let third = on(&home, gesture, "same-2");
            home.adopt_gesture(gesture, ReplayActor::System, None)
                .unwrap();
            assert!(holds(&home, MAIN, &[first, second, third]));
            third
        };
        disk.crash();
        let home = open(&disk, schema(), &clock());
        let fourth = on(&home, MAIN, "same-3");
        // The named side consumes no MAIN reservation. Adoption does.
        assert_eq!([first, third, fourth].as_slice(), expected);
        assert!(!expected.contains(&second));
        assert!(holds(&home, MAIN, &[first, second, third, fourth]));
    }
}

#[test]
fn nested_gestures_inherit_the_named_root_even_after_unrelated_forks() {
    let birth = |nested| {
        let home = open(&RamDisk::new(), schema(), &clock());
        if nested {
            let _other = fork(&home, DurabilityPolicy::MemoryOnly);
        }
        let side = home
            .fork(
                MAIN,
                DurabilityPolicy::PowerLossDurable,
                ForkNote::Name("design".into()),
            )
            .unwrap();
        if !nested {
            return on(&home, side, "part");
        }
        let outer = home.begin_gesture(side, None).unwrap();
        let inner = home.begin_gesture(outer, None).unwrap();
        let row = on(&home, inner, "part");
        home.adopt_gesture(inner, ReplayActor::System, None)
            .unwrap();
        home.adopt_gesture(outer, ReplayActor::System, None)
            .unwrap();
        assert!(holds(&home, side, &[row]));
        row
    };
    assert_eq!(birth(false), birth(true));
}

#[test]
fn replay_and_checkpoint_keep_the_original_writer_key() {
    use worth_store::BirthKey;
    let control = commit_many(&open(&RamDisk::new(), schema(), &clock()), MAIN, "same", 3);
    for checkpoint in [false, true] {
        let disk = RamDisk::new();
        {
            let home = open(&disk, schema(), &clock());
            assert_eq!(on(&home, MAIN, "same-0"), control[0]);
            if checkpoint {
                home.checkpoint().unwrap();
            }
            assert_eq!(on(&home, MAIN, "same-1"), control[1]);
        }
        disk.crash();
        let settings = config(&clock()).birth_key(BirthKey::new([82; 32]).unwrap());
        let (reopened, report) = Home::open(RamMedia::new(&disk), schema(), settings).unwrap();
        assert_eq!(report.from_checkpoint, checkpoint);
        assert!(report.replayed > 0);
        assert_eq!(on(&reopened, MAIN, "same-2"), control[2]);
        assert!(holds(&reopened, MAIN, &control));
    }
}
