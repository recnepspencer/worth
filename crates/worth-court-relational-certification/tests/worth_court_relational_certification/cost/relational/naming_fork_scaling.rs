//! S18 over persistent naming: forks and the commits beside them cost the same
//! at ten times the named records, ten times the branches, ten times the depth
//! of a linear history in which every edit forks, or behind a hundred
//! acknowledged checkpoints and ten times the group log between the fork point
//! and the checkpoint. Allocations are counted by the binary's global allocator
//! and attributed to naming by stack (`allocation_attribution`), so no
//! production counter is involved.
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::allocation_attribution::{self, ratio, Share};
use super::composed_world::World;
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::lineage::PersistentNameIdentity;

const BOUND: f64 = 1.1;
/// A regroup rewrites rows in trees of live groups and members, whose depth
/// gains a level per doubling: the bound `naming_scaling` gives any regroup.
const REGROUP_BOUND: f64 = 1.56;

/// The tracker counts every thread's allocations, so courts measuring in one
/// process take turns.
fn measuring_alone() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Naming's share of `run`, which must do some naming work.
fn naming_share<R>(run: impl FnOnce() -> R) -> Share {
    let (measured, _result) = allocation_attribution::measure_with(run);
    assert!(measured.naming.count > 0, "naming work is attributed");
    measured.naming
}

fn assert_flat(large: Share, small: Share, axis: &str) {
    assert_within(BOUND, large, small, axis);
}

fn assert_within(bound: f64, large: Share, small: Share, axis: &str) {
    let calls = ratio(large.count, small.count);
    let bytes = ratio(large.bytes, small.bytes);
    println!("{axis}: naming {small:?} -> {large:?}, calls x{calls:.3}, bytes x{bytes:.3}");
    assert!(calls <= bound && bytes <= bound, "{axis}");
}

/// What one fork or one commit costs naming in a world.
struct Costs {
    head_fork: Share,
    fork_behind: Share,
    first_commit_behind: Share,
    first_regroup_behind: Share,
    main_commit: Share,
    runtime_fork: Share,
}

impl Costs {
    fn assert_flat_from(&self, small: &Self, axis: &str) {
        let pairs = [
            ("head fork", self.head_fork, small.head_fork),
            ("fork behind the head", self.fork_behind, small.fork_behind),
            (
                "first commit on a fork behind the head",
                self.first_commit_behind,
                small.first_commit_behind,
            ),
            ("commit on main", self.main_commit, small.main_commit),
            ("runtime fork", self.runtime_fork, small.runtime_fork),
        ];
        for (operation, large, small) in pairs {
            assert_flat(large, small, &format!("{axis}, {operation}"));
        }
        assert_within(
            REGROUP_BOUND,
            self.first_regroup_behind,
            small.first_regroup_behind,
            &format!("{axis}, first regroup on a fork behind the head"),
        );
    }
}

fn authored(world: &World, prefix: &str, count: usize) -> Vec<PersistentNameIdentity> {
    let keys: Vec<String> = (0..count).map(|i| format!("{prefix}.{i}")).collect();
    for batch in keys.chunks(64) {
        world.authored(&world.main(), batch);
    }
    keys.iter().map(|key| World::authored_name(key)).collect()
}

/// A commit authoring two names.
fn edit(world: &World, basis: AdmittedRelationalBranchBasis, key: &str) {
    world.authored(&basis, &[format!("{key}.a"), format!("{key}.b")]);
}

/// A world of `names` named records, most of them grouped, and `branches`
/// branches, half forked at a head and half behind one.
fn costs_over(names: usize, branches: usize) -> Costs {
    let world = World::new();
    let names = authored(&world, "background", names);
    world.group(&world.main(), &names, 8);
    for branch in 0..branches / 2 {
        let behind = world.main();
        edit(&world, world.main(), &format!("between.{branch}"));
        world.fork(&format!("head.{branch}"));
        world.fork_at(&format!("behind.{branch}"), &behind);
    }
    let behind = world.main();
    let (intents, plan) = World::partition(vec![vec![names[7]]]);
    world.commit(&world.main(), intents, plan);
    edit(&world, world.main(), "ahead");

    let head_fork = naming_share(|| world.fork("measured.head"));
    let fork_behind = naming_share(|| world.fork_at("measured.behind", &behind));
    let basis = world.branch("measured.behind");
    let first_commit_behind = naming_share(|| edit(&world, basis, "on.fork"));
    let basis = world.branch("measured.behind");
    let first_regroup_behind = naming_share(|| {
        let (intents, plan) = World::partition(vec![vec![names[15]]]);
        world.commit(&basis, intents, plan)
    });
    let basis = world.main();
    let main_commit = naming_share(|| edit(&world, basis, "on.main"));
    let runtime_fork = naming_share(|| world.runtime.fork().unwrap());
    Costs {
        head_fork,
        fork_behind,
        first_commit_behind,
        first_regroup_behind,
        main_commit,
        runtime_fork,
    }
}

#[test]
fn fork_and_commit_naming_work_stays_flat_in_named_records_and_branches() {
    let _alone = measuring_alone();
    let _warm = costs_over(64, 8);
    let one = costs_over(64, 8);
    costs_over(640, 8).assert_flat_from(&one, "10x named records");
    costs_over(64, 80).assert_flat_from(&one, "10x branches");
}

/// The last step of a history in which every edit forks behind its branch's
/// head and commits on the fork: `(fork, commit)`.
fn last_step_at_depth(depth: usize) -> (Share, Share) {
    let world = World::new();
    let names = authored(&world, "background", 64);
    world.group(&world.main(), &names, 8);
    let mut current = world.main();
    for step in 1..depth {
        let undone = current;
        edit(&world, undone.clone(), &format!("undone.{step}"));
        let next = format!("step.{step}");
        world.fork_at(&next, &undone);
        edit(&world, world.branch(&next), &format!("kept.{step}"));
        current = world.branch(&next);
    }
    let undone = current;
    edit(&world, undone.clone(), "undone.last");
    let fork = naming_share(|| world.fork_at("step.last", &undone));
    let basis = world.branch("step.last");
    let commit = naming_share(|| edit(&world, basis, "kept.last"));
    (fork, commit)
}

#[test]
fn fork_and_commit_naming_work_stays_flat_in_forking_history_depth() {
    let _alone = measuring_alone();
    let _warm = last_step_at_depth(4);
    let (fork_20, commit_20) = last_step_at_depth(20);
    let (fork_200, commit_200) = last_step_at_depth(200);
    assert_flat(fork_200, fork_20, "history depth 20 -> 200, fork behind");
    assert_flat(commit_200, commit_20, "history depth 20 -> 200, commit");
}

/// What one fork behind acknowledged checkpoints, and the first commits on it,
/// cost naming.
struct CheckpointedCosts {
    fork: Share,
    commit: Share,
    regroup: Share,
    /// The same commits on a second fork, whose pages the first one faulted.
    resident_commit: Share,
    resident_regroup: Share,
    /// `resident_regroup` outside the name index: group state's share.
    resident_group_state: Share,
}

/// A larger world, and what its size is known to grow besides a fork.
struct Axis {
    name: &'static str,
    log: GroupLog,
    /// Cold pages fill up to their row and byte budgets, so a first touch that
    /// faults them costs up to one full page where a small world faulted part
    /// of one. Printed, and held to the bound only where `false`.
    fills_pages: bool,
    /// A name-index row carries every retained revision of its name, so a write
    /// decodes them all. Printed, and held to the bound only where `false`.
    lengthens_name_rows: bool,
}

impl CheckpointedCosts {
    /// The operations that cost more than `BOUND` times `small`'s.
    fn over_bound(&self, small: &Self, axis: &Axis) -> Vec<String> {
        let (cold, names) = (!axis.fills_pages, !axis.lengthens_name_rows);
        [
            ("fork", true, self.fork, small.fork),
            ("first commit, pages cold", cold, self.commit, small.commit),
            (
                "first regroup, pages cold",
                cold,
                self.regroup,
                small.regroup,
            ),
            (
                "first commit, pages resident",
                true,
                self.resident_commit,
                small.resident_commit,
            ),
            (
                "first regroup, pages resident",
                names,
                self.resident_regroup,
                small.resident_regroup,
            ),
            (
                "first regroup, pages resident, group state alone",
                true,
                self.resident_group_state,
                small.resident_group_state,
            ),
        ]
        .into_iter()
        .filter(|(operation, held, large, small)| {
            let calls = ratio(large.count, small.count);
            let bytes = ratio(large.bytes, small.bytes);
            let reported = if *held { "" } else { " (reported)" };
            println!(
                "{}, {operation}{reported}: naming {small:?} -> {large:?}, \
                 calls x{calls:.3}, bytes x{bytes:.3}",
                axis.name
            );
            *held && (calls > BOUND || bytes > BOUND)
        })
        .map(|(operation, ..)| format!("{}, {operation}", axis.name))
        .collect()
    }
}

/// One group-log record: a member leaves the group its leader anchors, or joins
/// it again. Successive pairs cycle through every group and member, so after a
/// pair every group is whole again.
fn regroup(world: &World, names: &[PersistentNameIdentity], step: usize) {
    let (groups, round) = (names.len() / 8, step / 2);
    let whole = &names[8 * (round % groups)..][..8];
    let group = match step % 2 {
        0 => vec![whole[1 + (round / groups) % 7]],
        _ => whole.to_vec(),
    };
    let (intents, plan) = World::partition(vec![group]);
    assert!(
        world.commit(&world.main(), intents, plan) > 0,
        "a group-log record"
    );
}

/// The group-log records and checkpoints around a measured fork point.
#[derive(Clone, Copy)]
struct GroupLog {
    before: usize,
    after: usize,
    /// Acknowledged evenly among the records after the fork point.
    checkpoints: usize,
}

fn costs_behind(log: GroupLog) -> CheckpointedCosts {
    let world = World::durable();
    let names = authored(&world, "background", 64);
    world.group(&world.main(), &names, 8);
    for step in 0..log.before {
        regroup(&world, &names, step);
    }
    let behind = world.main();
    let mut step = log.before;
    for checkpoint in 1..=log.checkpoints {
        while step < log.before + log.after * checkpoint / log.checkpoints {
            regroup(&world, &names, step);
            step += 1;
        }
        world.acknowledge_checkpoint();
    }
    for step in step..log.before + log.after {
        regroup(&world, &names, step);
    }
    let fork = naming_share(|| world.fork_at("measured.behind", &behind));
    let first_steps = |branch: &str| {
        let basis = world.branch(branch);
        let commit = naming_share(|| edit(&world, basis, "on.fork"));
        let basis = world.branch(branch);
        let (regroup, _) = allocation_attribution::measure_with(|| {
            let (intents, plan) = World::partition(vec![vec![names[15]]]);
            world.commit(&basis, intents, plan)
        });
        (commit, regroup)
    };
    let (commit, regroup) = first_steps("measured.behind");
    world.fork_at("measured.resident", &behind);
    let (resident_commit, resident) = first_steps("measured.resident");
    CheckpointedCosts {
        fork,
        commit,
        regroup: regroup.naming,
        resident_commit,
        resident_regroup: resident.naming,
        resident_group_state: Share {
            count: resident.naming.count - resident.name_index.count,
            bytes: resident.naming.bytes - resident.name_index.bytes,
        },
    }
}

/// `small` against each of `larger`, every axis printed before any fails.
fn assert_flat_behind(small: GroupLog, larger: &[Axis]) {
    let _alone = measuring_alone();
    let _warm = costs_behind(small);
    let one = costs_behind(small);
    let over: Vec<_> = larger
        .iter()
        .flat_map(|axis| costs_behind(axis.log).over_bound(&one, axis))
        .collect();
    assert!(over.is_empty(), "{over:#?}");
}

const fn log(before: usize, after: usize, checkpoints: usize) -> GroupLog {
    GroupLog {
        before,
        after,
        checkpoints,
    }
}

const fn axis(name: &'static str, log: GroupLog) -> Axis {
    Axis {
        name,
        log,
        fills_pages: false,
        lengthens_name_rows: false,
    }
}

const fn volume(name: &'static str, log: GroupLog) -> Axis {
    Axis {
        fills_pages: true,
        ..axis(name, log)
    }
}

#[test]
fn fork_and_commit_naming_work_stays_flat_behind_acknowledged_checkpoints() {
    assert_flat_behind(
        log(0, 100, 1),
        &[
            axis("acknowledged checkpoints 1 -> 10", log(0, 100, 10)),
            axis("acknowledged checkpoints 1 -> 100", log(0, 100, 100)),
        ],
    );
}

#[test]
fn fork_and_commit_naming_work_stays_flat_in_group_log_volume_behind_checkpoints() {
    assert_flat_behind(
        log(0, 10, 1),
        &[
            volume("10x group log between fork and checkpoint", log(0, 100, 1)),
            volume("10x group log, checkpoints 1 -> 10", log(0, 100, 10)),
            volume("10x group log, checkpoints 1 -> 100", log(0, 100, 100)),
        ],
    );
}

#[test]
fn fork_and_group_state_work_stays_flat_in_group_log_volume_before_the_fork() {
    // Whole cycles of `regroup`, so both worlds fork at the same groups.
    assert_flat_behind(
        log(112, 10, 1),
        &[Axis {
            lengthens_name_rows: true,
            ..volume("10x group log before the fork", log(1120, 10, 1))
        }],
    );
}

#[test]
fn fork_and_commit_naming_work_stays_flat_in_group_log_volume_without_a_checkpoint() {
    assert_flat_behind(
        log(0, 10, 0),
        &[axis("10x group log, no checkpoint", log(0, 100, 0))],
    );
}
