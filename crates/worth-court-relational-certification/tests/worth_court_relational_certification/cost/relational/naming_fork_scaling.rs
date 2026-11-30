//! S18 over persistent naming: forks and the commits beside them cost the same
//! at ten times the named records, ten times the branches, or ten times the
//! depth of a linear history in which every edit forks. Allocations are counted
//! by the binary's global allocator and attributed to naming by stack
//! (`allocation_attribution`), so no production counter is involved.
use super::allocation_attribution::{self, ratio, Share};
use super::composed_world::World;
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::lineage::PersistentNameIdentity;

const BOUND: f64 = 1.1;
/// A regroup rewrites rows in trees of live groups and members, whose depth
/// gains a level per doubling: the bound `naming_scaling` gives any regroup.
const REGROUP_BOUND: f64 = 1.56;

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
    let _warm = last_step_at_depth(4);
    let (fork_20, commit_20) = last_step_at_depth(20);
    let (fork_200, commit_200) = last_step_at_depth(200);
    assert_flat(fork_200, fork_20, "history depth 20 -> 200, fork behind");
    assert_flat(commit_200, commit_20, "history depth 20 -> 200, commit");
}
