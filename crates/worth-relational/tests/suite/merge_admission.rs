//! A merge lands only what the target may hold: the merged rows keep every
//! unique declaration, the merge gate decides each touched entity at its
//! partition, including entities the source created, and a revocation or a
//! commit on the target racing the merge refuses it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use worth_authz::{Ability, BranchProtection, Grant, GrantTarget, Rights};
use worth_id::{BranchId, EntityId, ScopeKey, TableId};
use worth_relational::{
    ConflictReason, DurabilityPolicy, Error, GraphLaw, Home, MergeOptions, Sharing, MAIN,
};
use worth_store::{RamDisk, RamMedia};

use super::fixture::{clock, config, home, label, labelled, principal, schema_with, NODE, SCOPE};

const ACTOR: u64 = 40;
/// The actor's read and write grant on `SCOPE`.
const ROWS_GRANT: EntityId = EntityId::new(TableId::new(92), 1, 0);

fn on(home: &Home, branch: BranchId, name: &str) -> EntityId {
    home.act(branch, |tx| Ok(label(tx, name, 1))).unwrap().0
}

/// Shares `MAIN` and lets the actor merge `fork` into it, reading and
/// writing the rows of `SCOPE` only.
fn shared_main_with_fork(home: &Home) -> BranchId {
    let actor = principal(ACTOR);
    let fork = home.fork(MAIN, DurabilityPolicy::PowerLossDurable).unwrap();
    home.act(MAIN, |tx| {
        tx.set_principal(actor, true)?;
        let grants = [
            (2, &[Ability::Merge][..], GrantTarget::Branch(MAIN)),
            (3, &[Ability::Read][..], GrantTarget::Branch(fork)),
        ];
        for (slot, abilities, target) in grants {
            let id = EntityId::new(TableId::new(92), slot, 0);
            tx.grant(&Grant::allow(id, actor, Rights::of(abilities), target))?;
        }
        tx.grant(&Grant::allow(
            ROWS_GRANT,
            actor,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(SCOPE),
        ))
    })
    .unwrap();
    home.set_sharing(MAIN, Sharing::Shared(BranchProtection::open()))
        .unwrap();
    fork
}

fn as_actor() -> MergeOptions {
    MergeOptions {
        actor: Some(principal(ACTOR)),
        ..MergeOptions::default()
    }
}

fn exists(home: &Home, entity: EntityId) -> bool {
    home.begin(MAIN).unwrap().exists(entity).unwrap()
}

#[test]
fn branches_that_each_create_one_unique_value_do_not_merge() {
    let home = home();
    labelled(&home, "base", 1);
    let fork = home.fork(MAIN, DurabilityPolicy::PowerLossDurable).unwrap();
    let ours = on(&home, MAIN, "taken");
    let theirs = on(&home, fork, "taken");
    let refused = home.merge_branch(MAIN, fork, &MergeOptions::default());
    assert!(
        matches!(
            refused,
            Err(Error::Law {
                law: GraphLaw::Uniqueness,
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
        home.merge_branch(MAIN, fork, &as_actor()).unwrap();
        assert!(exists(&home, inside));
        let outside = home
            .act(fork, |tx| tx.create(NODE, 0, ScopeKey::new(2)))
            .unwrap()
            .0;
        let refused = home.merge_branch(MAIN, fork, &as_actor());
        assert!(
            matches!(refused, Err(Error::Authz(_))),
            "an entity outside the actor's partitions is not merged (target moved: \
             {target_moved}): {refused:?}"
        );
        assert!(!exists(&home, outside));
    }
}

/// A home whose derived producer runs `race` once, while the next merge
/// commit seals: after the merge gate admitted it, before it publishes.
fn racing_home(race: impl Fn(&Home) + Send + Sync + 'static) -> (Home, Arc<AtomicBool>) {
    let armed = Arc::new(AtomicBool::new(false));
    let handle: Arc<OnceLock<Home>> = Arc::new(OnceLock::new());
    let (trigger, raced) = (armed.clone(), handle.clone());
    let schema = schema_with(move |_, _| {
        if trigger.swap(false, Ordering::SeqCst) {
            race(raced.get().expect("the home is open"));
        }
    });
    let home = Home::open(RamMedia::new(&RamDisk::new()), schema, config(&clock()))
        .unwrap()
        .0;
    assert!(handle.set(home.clone()).is_ok());
    (home, armed)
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
    let refused = home.merge_branch(MAIN, fork, &as_actor());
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
    let fork = home.fork(MAIN, DurabilityPolicy::PowerLossDurable).unwrap();
    on(&home, MAIN, "ours");
    let theirs = on(&home, fork, "theirs");
    armed.store(true, Ordering::SeqCst);
    let refused = home.merge_branch(MAIN, fork, &MergeOptions::default());
    assert!(!armed.load(Ordering::SeqCst), "the race ran");
    assert_eq!(refused, Err(Error::HeadMoved { branch: MAIN }));
    assert!(!exists(&home, theirs));
    home.merge_branch(MAIN, fork, &MergeOptions::default())
        .unwrap();
    assert!(exists(&home, theirs), "a fresh merge plans on the new head");
}
