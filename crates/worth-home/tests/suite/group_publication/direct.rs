//! A direct branch movement must let a queued writer take its lanes
//! while a subscriber is still handling the movement.

use std::sync::Mutex;

use super::*;
use crate::suite::fixture::{on, OWNS};
use worth_authz::BranchProtection;
use worth_home::{ForkNote, MergeOptions};
use worth_relational::{DurabilityPolicy, Sharing};

#[test]
fn a_queued_head_fence_sees_an_earlier_sibling_on_the_same_fork() {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
    let home = Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0;
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let expected = home.branch_head(fork).unwrap();
    let mut first = home.begin(fork, None).unwrap();
    label(&mut first, "first", 1);
    let mut fenced = home.begin(fork, None).unwrap();
    fenced.expect_head(&expected).unwrap();
    label(&mut fenced, "disjoint", 2);

    // The parked commit only advances MAIN. Only the first sibling moves the fork.
    let lead = pause(&home, &gate);
    let first = enqueue(&home, first);
    let fenced = enqueue(&home, fenced);
    gate.release();
    assert!(lead.finish("leader").is_committed());
    assert!(first.finish("first").is_committed());
    assert!(matches!(
        fenced.finish("fenced"),
        CommitOutcome::ProvenNoEffect(Error::HeadMoved { branch, .. }) if branch == fork
    ));
}

#[derive(Clone, Copy)]
enum Movement {
    Share,
    Undo,
    Merge,
    Fork,
}

fn reenter(movement: Movement) {
    let manifest = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &manifest);
    let home = Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0;
    let parent = on(&home, MAIN, "parent");
    let child = on(&home, MAIN, "child");
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    // Moving this edge onto or off MAIN changes the relation epoch.
    if matches!(movement, Movement::Fork) {
        // The fork installs a new posture through the once-only Home
        // metadata path. Its grant basis is shared with the source.
        admit(&home, principal(1), SCOPE, &[Ability::Read]);
    } else if !matches!(movement, Movement::Share) {
        let branch = if matches!(movement, Movement::Undo) {
            MAIN
        } else {
            fork
        };
        home.act(branch, |tx| tx.relate(OWNS, child, parent))
            .unwrap();
    }
    let watch = home.watch_posture();
    let callback = Arc::new(Gate::default());
    let created = Arc::new(Mutex::new(None));
    let (owner, parked, result) = (home.clone(), callback.clone(), created.clone());
    callback.arm();
    watch
        .listen(move || {
            parked.pass();
            let id = on(&owner, fork, "callback");
            *result.lock().unwrap() = Some(id);
        })
        .unwrap();
    let owner = home.clone();
    let mut moving = spawn(move || match movement {
        Movement::Share => owner
            .set_sharing(MAIN, Sharing::Shared(BranchProtection::open()), None)
            .map(drop),
        Movement::Undo => owner
            .undo(&owner.branch_head(MAIN).unwrap(), None)
            .map(drop),
        Movement::Merge => owner
            .merge_branch(MAIN, fork, &MergeOptions::default(), None)
            .map(drop),
        Movement::Fork => owner
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .map(drop),
    });
    callback.await_parked();
    if matches!(movement, Movement::Fork) {
        let (changes, missed) = watch.poll().unwrap();
        assert_eq!((changes.len(), missed), (1, 0));
        assert!(!changes[0].authority);
        assert_eq!(changes[0].branches.len(), 1);
        assert_ne!(changes[0].branches[0], MAIN);
        assert_ne!(changes[0].branches[0], fork);
    }
    // Getting as far as manifest replacement proves MAIN is already free.
    manifest.arm();
    let owner = home.clone();
    let writer = spawn(move || on(&owner, MAIN, "strict leader"));
    manifest.await_parked();
    callback.release();
    await_admission(&home, 0, &mut moving);
    manifest.release();
    let main = writer.finish("strict MAIN commit");
    moving.finish("movement and callback").unwrap();
    let nested = created.lock().unwrap().unwrap();
    assert!(home.begin(MAIN, None).unwrap().exists(main).unwrap());
    assert!(home.begin(fork, None).unwrap().exists(nested).unwrap());
}

#[test]
fn sharing_releases_main_before_the_posture_callback() {
    reenter(Movement::Share);
}

#[test]
fn undo_releases_main_before_the_posture_callback() {
    reenter(Movement::Undo);
}

#[test]
fn fast_forward_releases_both_merge_lanes_before_the_posture_callback() {
    reenter(Movement::Merge);
}

#[test]
fn fork_releases_its_source_lane_before_the_posture_callback() {
    reenter(Movement::Fork);
}
