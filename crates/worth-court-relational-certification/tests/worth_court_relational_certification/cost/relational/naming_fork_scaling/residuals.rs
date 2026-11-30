//! Allocation slopes for departed members and historical checkpoint capture.

use super::allocation_attribution::measure_total;
use super::{authored, naming_share, regroup, Share, World};

fn departed_members(departed: usize) -> Share {
    let world = World::new();
    let names = authored(&world, "member", departed + 2);
    // Move each departed member out of the same group, leaving two live members.
    world.group(&world.main(), &names, names.len());
    for &name in &names[2..] {
        world.group(&world.main(), &[name], 1);
    }
    let cutoff = world.main();
    world.group(&world.main(), &[names[1]], 1);
    world.fork_at("measured.behind", &cutoff);
    let branch = world.branch("measured.behind");
    naming_share(|| world.group(&branch, &[names[1]], 1))
}

fn capture_fork(rows: usize, historical: bool) -> Share {
    let world = World::durable();
    let names = authored(&world, "member", rows);
    world.group(&world.main(), &names, 8);
    let cutoff = world.main();
    for step in 0..rows {
        regroup(&world, &names, step);
    }
    world.acknowledge_checkpoint();
    let basis = if historical { cutoff } else { world.main() };
    world.fork_at("measured.capture", &basis);
    measure_total(|| world.capture_checkpoint()).0
}

#[test]
fn reports_departed_members_and_historical_capture_cost() {
    let small = departed_members(40);
    let large = departed_members(400);
    println!("departed members 40 -> 400: {small:?} -> {large:?}");
    let small = capture_fork(40, true);
    let large = capture_fork(400, true);
    println!("historical capture, names and regroup records 40 -> 400: {small:?} -> {large:?}");
    let small = capture_fork(40, false);
    let large = capture_fork(400, false);
    println!("head capture, names and regroup records 40 -> 400: {small:?} -> {large:?}");
}
