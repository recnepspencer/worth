//! A withdrawal made on a branch forked before the point holds there in the
//! child: the branch's own fork never takes it for something inherited.

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{ForkNote, ForkPlan, Home, LaterAuthority, Restored};
use worth_id::{BranchId, EntityId};
use worth_relational::{DurabilityPolicy, ForkGrantCeiling, MAIN};
use worth_store::RamDisk;

use super::{change, grant_id, Archived};
use crate::suite::fixture::{admit, home, principal, SCOPE};

/// A home whose one member may enter `MAIN`, and a fork of it under
/// `ceiling`.
fn forked(ceiling: ForkGrantCeiling) -> (Home, EntityId, BranchId) {
    let (home, who) = (home(), principal(1));
    admit(&home, who, SCOPE, &[Ability::Read]);
    let plan = ForkPlan {
        ceiling,
        ..ForkPlan::from(DurabilityPolicy::PowerLossDurable)
    };
    let fork = home.fork(MAIN, plan, ForkNote::None).unwrap();
    (home, who, fork)
}

/// The child of `home` as it stands, with `later` written after the point
/// and applied to it as the one withdrawal.
fn withdrawn(home: &Home, later: &Grant) -> Home {
    let mut archived = Archived::start(home);
    change(home, |tx| tx.grant(later));
    let chain = archived.through_now(home);
    let Restored::Child(child, report) =
        archived.restore(&chain, &RamDisk::new(), LaterAuthority::Apply)
    else {
        panic!("the withdrawal is applicable");
    };
    let found = report.later_revocations;
    assert_eq!((found.grants, found.inapplicable), (1, 0));
    *child
}

/// Whether `who` may enter `branch`, and whether it may fork it.
fn rights_on(home: &Home, who: EntityId, branch: BranchId) -> [bool; 2] {
    let view = home.view(branch, who, None).unwrap();
    [Ability::Enter, Ability::Fork].map(|ability| view.allows_on_branch(ability).unwrap())
}

#[test]
fn an_emergency_denial_on_a_fork_closes_it_in_the_child() {
    let (home, who, fork) = forked(ForkGrantCeiling::inherit_all());
    assert_eq!(rights_on(&home, who, fork), [true, false]);
    let enter = Rights::of(&[Ability::Enter]);
    let denial = Grant::deny(grant_id(1), who, enter, GrantTarget::Branch(fork)).emergency(fork);
    let child = withdrawn(&home, &denial);
    assert_eq!(rights_on(&home, who, fork), [false, false]);
    assert_eq!(rights_on(&child, who, fork), [false, false]);
    assert_eq!(rights_on(&child, who, MAIN), [true, false]);
}

#[test]
fn an_allow_narrowed_on_a_fork_that_inherited_none_keeps_what_is_left() {
    let (home, who, fork) = forked(ForkGrantCeiling::nothing());
    let allow = |abilities: &[Ability]| {
        let rights = Rights::of(abilities);
        Grant::allow(grant_id(1), who, rights, GrantTarget::Branch(fork))
    };
    change(&home, |tx| {
        tx.grant(&allow(&[Ability::Enter, Ability::Fork]))
    });
    assert_eq!(rights_on(&home, who, fork), [true, true]);
    let narrowed = allow(&[Ability::Enter]);
    let child = withdrawn(&home, &narrowed);
    assert_eq!(rights_on(&child, who, fork), [true, false]);
    let held = child.grants_on(GrantTarget::Branch(fork)).unwrap();
    assert_eq!(held, [narrowed]);
}
