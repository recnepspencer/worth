//! A merge lands only what the target may hold: the merged rows keep every
//! unique declaration, the merge gate decides each touched entity at its
//! partition, including entities the source created, and a revocation or a
//! commit on the target racing the merge refuses it.

use std::sync::atomic::Ordering;

use worth_authz::GrantTarget;
use worth_id::{EntityId, ScopeKey};
use worth_relational::{
    no_note, ConflictReason, DurabilityPolicy, Error, Home, MergeOptions, MAIN,
};
use worth_value::GraphBreach;

use super::fixture::{
    as_actor, home, labelled, on, racing_home, shared_main_with_fork, NODE, ROWS_GRANT, SCOPE,
};

fn exists(home: &Home, entity: EntityId) -> bool {
    home.begin(MAIN, None).unwrap().exists(entity).unwrap()
}

#[test]
fn branches_that_each_create_one_unique_value_do_not_merge() {
    let home = home();
    labelled(&home, "base", 1);
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let ours = on(&home, MAIN, "taken");
    let theirs = on(&home, fork, "taken");
    let refused = home.merge_branch(MAIN, fork, &MergeOptions::default(), None);
    assert!(
        matches!(
            refused,
            Err(Error::Law {
                law: GraphBreach::Uniqueness,
                ..
            })
        ),
        "{refused:?}"
    );
    assert!(exists(&home, ours) && !exists(&home, theirs));
}

#[test]
fn the_merge_gate_decides_an_entity_the_source_created_at_its_partition() {
    // Unmoved, `MAIN` fast-forwards; moved, the merge is a merge commit.
    for target_moved in [false, true] {
        let home = home();
        let fork = shared_main_with_fork(&home);
        if target_moved {
            on(&home, MAIN, "ours");
        }
        let inside = on(&home, fork, "inside");
        home.merge_branch(MAIN, fork, &as_actor(), None).unwrap();
        assert!(exists(&home, inside));
        let outside = home
            .act(fork, |tx| tx.create(NODE, 0, ScopeKey::new(2)))
            .unwrap()
            .0;
        let refused = home.merge_branch(MAIN, fork, &as_actor(), None);
        assert!(
            matches!(refused, Err(Error::Authz(_))),
            "an entity outside the actor's partitions is not merged (target moved: \
             {target_moved}): {refused:?}"
        );
        assert!(!exists(&home, outside));
    }
}

#[test]
fn a_revocation_racing_a_merge_commit_refuses_it() {
    let (home, armed) = racing_home(|home| {
        home.act(MAIN, |tx| tx.revoke(GrantTarget::Scope(SCOPE), ROWS_GRANT))
            .unwrap();
    });
    let fork = shared_main_with_fork(&home);
    on(&home, MAIN, "ours");
    let theirs = on(&home, fork, "theirs");
    armed.store(true, Ordering::SeqCst);
    let refused = home.merge_branch(MAIN, fork, &as_actor(), None);
    assert!(!armed.load(Ordering::SeqCst), "the race ran");
    assert_eq!(
        refused,
        Err(Error::Conflict(ConflictReason::ReadSetChanged))
    );
    assert!(!exists(&home, theirs));
}

#[test]
fn a_commit_on_the_target_racing_a_merge_commit_refuses_it() {
    let (home, armed) = racing_home(|home| {
        on(home, MAIN, "raced");
    });
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    on(&home, MAIN, "ours");
    let theirs = on(&home, fork, "theirs");
    armed.store(true, Ordering::SeqCst);
    let refused = home.merge_branch(MAIN, fork, &MergeOptions::default(), None);
    assert!(!armed.load(Ordering::SeqCst), "the race ran");
    assert_eq!(refused, Err(Error::HeadMoved { branch: MAIN }));
    assert!(!exists(&home, theirs));
    home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    assert!(exists(&home, theirs), "a fresh merge plans on the new head");
}
