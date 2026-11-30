//! Fork and commit allocation slopes with growing undo ancestry.

use super::{
    allocation_attribution, assert_flat, authored, edit, naming_share,
    AdmittedRelationalBranchBasis, Share, World,
};

/// The last step of a history in which every edit forks behind its branch's
/// head and commits on the fork: `(fork, commit)`.
fn last_step_at_depth(depth: usize, regroup: bool) -> (Share, allocation_attribution::Allocations) {
    let world = World::new();
    let names = authored(&world, "background", 64);
    world.group(&world.main(), &names, 8);
    let commit_step = |basis: AdmittedRelationalBranchBasis, step: &str| {
        if regroup {
            world.group(&basis, &[names[7]], 1);
        } else {
            edit(&world, basis, step);
        }
    };
    let mut current = world.main();
    for step in 1..depth {
        let undone = current;
        commit_step(undone.clone(), &format!("undone.{step}"));
        let next = format!("step.{step}");
        world.fork_at(&next, &undone);
        edit(&world, world.branch(&next), &format!("kept.{step}"));
        current = world.branch(&next);
    }
    let undone = current;
    commit_step(undone.clone(), "undone.last");
    let fork = naming_share(|| world.fork_at("step.last", &undone));
    let basis = world.branch("step.last");
    let commit = allocation_attribution::measure(|| {
        if regroup {
            world.group(&basis, &[names[6]], 1);
        } else {
            commit_step(basis, "kept.last");
        }
    });
    (fork, commit)
}

#[test]
fn fork_and_commit_naming_work_stays_flat_in_forking_history_depth() {
    let _warm = last_step_at_depth(4, false);
    let (fork_20, commit_20) = last_step_at_depth(20, false);
    let (fork_200, commit_200) = last_step_at_depth(200, false);
    assert_flat(fork_200, fork_20, "history depth 20 -> 200, fork behind");
    assert_flat(
        commit_200.naming,
        commit_20.naming,
        "history depth 20 -> 200, commit",
    );
}

#[test]
fn group_state_regroup_work_stays_flat_in_undo_chain_depth() {
    let (_, shallow) = last_step_at_depth(20, true);
    let (_, deep) = last_step_at_depth(200, true);
    println!(
        "undo-chain depth 20 -> 200, name index: {:?} -> {:?}",
        shallow.name_index, deep.name_index
    );
    assert_flat(
        deep.naming_outside_index(),
        shallow.naming_outside_index(),
        "group state at undo-chain depth 20 -> 200",
    );
}
