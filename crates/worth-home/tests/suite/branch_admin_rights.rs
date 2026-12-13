//! A fork, a deletion and a protection change bound to a principal are
//! decided by the spine on the very root they publish onto: a branch right
//! revoked after a front door's own check refuses the door itself, with
//! nothing moved, while the right still held admits it.

use worth_authz::{Ability, BranchProtection, Grant, GrantTarget, Rights};
use worth_home::{ForkNote, ForkPlan, Home};
use worth_id::{BranchId, EntityId, TableId};
use worth_relational::{DurabilityPolicy, Error, Sharing, MAIN};

use super::fixture::{home, principal};

const ADMIN: u64 = 70;
const DOORS: [Ability; 3] = [Ability::Fork, Ability::Delete, Ability::Protect];

fn grant_id() -> EntityId {
    EntityId::new(TableId::new(97), ADMIN, 0)
}

/// A fresh branch on which the admin holds entry and every door's right.
fn administered(home: &Home) -> BranchId {
    let branch = home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    let rights = Rights::of(&[
        Ability::Enter,
        Ability::Fork,
        Ability::Delete,
        Ability::Protect,
    ]);
    home.act(MAIN, |tx| {
        tx.set_principal(principal(ADMIN), true)?;
        tx.grant(&Grant::allow(
            grant_id(),
            principal(ADMIN),
            rights,
            GrantTarget::Branch(branch),
        ))
    })
    .unwrap();
    branch
}

/// Exercises `ability`'s door on `branch` as the admin.
fn door(home: &Home, branch: BranchId, ability: Ability) -> Result<(), Error> {
    let by = Some(principal(ADMIN));
    match ability {
        Ability::Fork => {
            let plan = ForkPlan {
                by,
                ..ForkPlan::from(DurabilityPolicy::MemoryOnly)
            };
            home.fork(branch, plan, ForkNote::None).map(drop)
        }
        Ability::Delete => home
            .delete_branch(branch, by, worth_home::DeleteNote::None)
            .map(drop),
        _ => {
            let protection = BranchProtection::open().forbid_merge_into();
            (home.set_sharing(branch, Sharing::Shared(protection), by)).map(drop)
        }
    }
}

#[test]
fn a_branch_right_revoked_after_a_front_doors_check_refuses_the_door_itself() {
    for ability in DOORS {
        let home = home();
        let branch = administered(&home);
        let view = home.view(branch, principal(ADMIN), None).unwrap();
        assert!(view.permits(ability, GrantTarget::Branch(branch)).unwrap());
        home.act(MAIN, |tx| {
            tx.revoke(GrantTarget::Branch(branch), grant_id())
        })
        .unwrap();
        let (before, protection) = (home.branches().unwrap(), home.protection(branch).unwrap());
        let refused = door(&home, branch, ability);
        assert!(
            matches!(
                refused,
                Err(Error::Authz(worth_authz::Error::MissingRight { ability: missing, target, .. }))
                    if missing == ability && target == GrantTarget::Branch(branch)
            ),
            "{ability:?}: {refused:?}"
        );
        assert_eq!(home.branches().unwrap(), before, "{ability:?}");
        assert_eq!(home.protection(branch).unwrap(), protection, "{ability:?}");
    }
}

#[test]
fn a_branch_right_still_held_admits_its_door() {
    for ability in DOORS {
        let home = home();
        let branch = administered(&home);
        door(&home, branch, ability).unwrap_or_else(|refused| panic!("{ability:?}: {refused:?}"));
    }
}
