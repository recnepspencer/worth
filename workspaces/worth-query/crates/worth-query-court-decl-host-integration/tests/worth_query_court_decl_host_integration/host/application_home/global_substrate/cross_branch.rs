//! A cross-branch invariant judges every head move, whichever API moves it.
mod crash_barrier;
mod custody;
mod disclosure;
mod dst;
pub(super) mod projection;
mod scaling;
mod shared_reference;

use super::world::*;
use worth_query_host::facade::branches::{BranchEntry, BranchName};
use worth_query_host::facade::undo::UndoDenial;

pub(super) fn opened(path: Option<&std::path::Path>, initialize: bool) -> World {
    let world = World::open(path, initialize);
    let checked = world
        .home
        .install_cross_branch_projection(&world.projection)
        .expect("the projection installs from the opened heads");
    assert_eq!(
        checked.diverged_heads, 0,
        "every journaled count agrees with the rebuilt heads"
    );
    world
}

/// The live branches referencing `key`, as a principal granted the
/// projection's ability on the key's global setting reads them.
pub(super) fn referenced(world: &World, key: &str) -> usize {
    world
        .session(OWNER)
        .global()
        .cross_branch(&world.projection, &key.to_owned())
        .expect("the owner holds the projection's ability on every setting")
        .referenced_by
}

pub(super) fn cut(world: &World, name: &str) -> Result<BranchEntry, String> {
    let owner = world.session(OWNER);
    let branches = owner.branches();
    let main = branches.observe(owner.branch()).unwrap();
    branches
        .create_branch(
            owner.branch(),
            &BranchName::new(name).unwrap(),
            main.revision(),
        )
        .map_err(|denial| format!("{denial:?}"))
}

pub(super) fn enable(session: &Session<'_>, enabled: bool) -> Result<(), String> {
    enable_key(session, KEYS[0], enabled)
}

pub(super) fn enable_key(session: &Session<'_>, key: &str, enabled: bool) -> Result<(), String> {
    session
        .run(super::schema::branched::EnableGrant {
            key: key.to_owned(),
            enabled,
        })
        .map(drop)
        .map_err(|refusal| format!("{refusal:?}"))
}

fn enabled_grants(world: &World) -> usize {
    referenced(world, KEYS[0])
}

#[test]
fn configured_projection_guards_the_first_commit_after_open() {
    for path in [None, Some(super::directory())] {
        let world = World::open_with_projection(path.as_deref(), true);
        assert_eq!(enabled_grants(&world), 0);
        let branch = cut(&world, BRANCH).unwrap().branch();
        let owner = world.session(BRANCH_ONLY);
        enable(&owner.clone().on_branch(branch), true).unwrap();
        assert_eq!(enabled_grants(&world), 1);
        let refused = enable(&owner, true).unwrap_err();
        assert!(refused.contains("capacity_exceeded"), "{refused}");
    }
}

#[test]
fn a_commit_that_exceeds_capacity_across_branches_is_refused() {
    for path in [None, Some(super::directory())] {
        let world = opened(path.as_deref(), true);
        let branch = cut(&world, BRANCH)
            .expect("forking the seeded head fits")
            .branch();
        let holder = world.session(BRANCH_ONLY);
        enable(&world.session(BRANCH_ONLY).on_branch(branch), true)
            .expect("one enabled grant fits");
        assert_eq!(enabled_grants(&world), 1);

        let refused = enable(&holder, true).expect_err("a second enabled grant exceeds one");
        assert!(refused.contains("capacity_exceeded"), "{refused}");
        assert_eq!(
            enabled_grants(&world),
            1,
            "the refused commit moved no head"
        );
    }
}

#[test]
fn undoing_a_release_that_would_exceed_capacity_is_refused() {
    for path in [None, Some(super::directory())] {
        // The owner's seeded grant on `right` allows two enabled branches.
        let world = opened(path.as_deref(), true);
        let right = || KEYS[1].to_owned();
        let branch = cut(&world, BRANCH).unwrap().branch();
        assert_eq!(
            referenced(&world, KEYS[1]),
            2,
            "the fork inherited the grant"
        );
        let on_branch = world.session(OWNER).on_branch(branch);
        on_branch
            .run(super::schema::branched::EnableGrant {
                key: right(),
                enabled: false,
            })
            .expect("the owner releases the branch's grant");
        cut(&world, "b2").expect("the released grant left room for another fork");
        assert_eq!(referenced(&world, KEYS[1]), 2);

        let steps = on_branch.undo();
        let head = steps.cursor().unwrap().head;
        let undone = steps.undo(head);
        assert!(
            matches!(&undone, Err(UndoDenial::CrossBranchRefused { code }) if code == "capacity_exceeded"),
            "undo would enable a third grant: {undone:?}"
        );
        assert_eq!(referenced(&world, KEYS[1]), 2);
        assert_eq!(
            on_branch.undo().cursor().unwrap().head,
            head,
            "the branch head did not move"
        );
    }
}

#[test]
fn a_fork_inherits_contributions_and_deleting_a_branch_releases_them() {
    for path in [None, Some(super::directory())] {
        let world = opened(path.as_deref(), true);
        let holder = world.session(BRANCH_ONLY);
        enable(&holder, true).unwrap();
        cut(&world, BRANCH).expect_err("the fork would inherit a second grant");
        assert_eq!(
            enabled_grants(&world),
            1,
            "the refused fork installed no head"
        );

        enable(&holder, false).unwrap();
        let branch = cut(&world, BRANCH).expect("a fork without the grant fits");
        enable(&world.session(BRANCH_ONLY).on_branch(branch.branch()), true).unwrap();
        assert_eq!(enabled_grants(&world), 1);
        world
            .session(OWNER)
            .branches()
            .delete_branch(&BranchName::new(BRANCH).unwrap())
            .expect("the owner deletes the branch");
        assert_eq!(
            enabled_grants(&world),
            0,
            "deleting the branch released its grant"
        );
        enable(&holder, true).expect("the released capacity is available again");
    }
}

#[test]
fn reopening_rebuilds_the_projection_from_heads_and_keeps_judging() {
    let path = super::directory();
    let lease = worth_query_testkit_host::facade::host::checkpoint_capture::lease(128 << 20);
    let request = worth_execution::ExecutionRequest::leased(&lease);
    {
        let world = opened(Some(&path), true);
        let branch = cut(&world, BRANCH).unwrap().branch();
        enable(&world.session(BRANCH_ONLY).on_branch(branch), true).unwrap();
        world.home.close(&request).unwrap().reclaim();
    }
    let reopened = opened(Some(&path), false);
    assert_eq!(
        enabled_grants(&reopened),
        1,
        "the rebuild found the branch's grant"
    );
    let refused = enable(&reopened.session(BRANCH_ONLY), true).unwrap_err();
    assert!(refused.contains("capacity_exceeded"), "{refused}");
}

pub(super) fn close(world: World) {
    let lease = worth_query_testkit_host::facade::host::checkpoint_capture::lease(128 << 20);
    let request = worth_execution::ExecutionRequest::leased(&lease);
    world.home.close(&request).unwrap().reclaim();
}

#[test]
fn undo_after_reopen_selects_a_head_committed_before_it() {
    let path = super::directory();
    let right = || KEYS[1].to_owned();
    {
        let world = opened(Some(&path), true);
        let branch = cut(&world, BRANCH).unwrap().branch();
        let on_branch = world.session(OWNER).on_branch(branch);
        for enabled in [false, true, false] {
            on_branch
                .run(super::schema::branched::EnableGrant {
                    key: right(),
                    enabled,
                })
                .expect("the owner sets the branch's grant");
        }
        drop(on_branch);
        close(world);
    }
    // Reopening maps only the live heads, not the enabled head before them.
    let reopened = opened(Some(&path), false);
    assert_eq!(referenced(&reopened, KEYS[1]), 1);
    let branch = reopened
        .session(OWNER)
        .branches()
        .branch(&BranchName::new(BRANCH).unwrap())
        .unwrap()
        .expect("the branch survived reopen")
        .branch();
    let on_branch = reopened.session(OWNER).on_branch(branch);
    let steps = on_branch.undo();
    steps
        .undo(steps.cursor().unwrap().head)
        .expect("undo selects a head committed before reopen");
    assert_eq!(
        referenced(&reopened, KEYS[1]),
        2,
        "the undone head references the grant again"
    );
}

#[test]
fn reopening_with_an_archived_branch_keeps_its_contributions() {
    let path = super::directory();
    {
        let world = opened(Some(&path), true);
        cut(&world, BRANCH).unwrap();
        let owner = world.session(OWNER);
        let occurrence = world
            .home
            .branches()
            .installed_product_branches(&owner)
            .unwrap()
            .branches()
            .iter()
            .find(|branch| branch.branch_identity().name().as_str() == BRANCH)
            .expect("the cut branch is installed")
            .lifecycle_incarnation();
        world
            .home
            .branches()
            .archive(&owner, occurrence)
            .expect("the inactive branch archives");
        drop(owner);
        close(world);
    }
    let reopened = opened(Some(&path), false);
    assert_eq!(
        referenced(&reopened, KEYS[1]),
        2,
        "the archived head still references its grant"
    );
    cut(&reopened, "b2").expect_err("a third grant on the right exceeds two");
}
