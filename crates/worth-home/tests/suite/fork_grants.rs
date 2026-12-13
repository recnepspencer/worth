//! A fork receives its source's branch grants as they stand there: a grant
//! bound to a purpose stays bound to it, a delegated grant stays within its
//! parent's ceiling, and an emergency elevation never leaves the branch the
//! glass was broken on.

use worth_authz::{Ability, Grant, GrantTarget, PurposeId, Rights};
use worth_home::{BreakGlassReason, BreakGlassRequest, ForkNote, Home};
use worth_id::{BranchId, EntityId, TableId};
use worth_relational::{DurabilityPolicy, Reader, MAIN};

use super::fixture::{home, principal};

const HOLDER: u64 = 71;
const GRANTOR: u64 = 72;

fn grant_id(slot: u64) -> EntityId {
    EntityId::new(TableId::new(96), slot, 0)
}

fn on_main(abilities: &[Ability], slot: u64, who: u64) -> Grant {
    Grant::allow(
        grant_id(slot),
        principal(who),
        Rights::of(abilities),
        GrantTarget::Branch(MAIN),
    )
}

/// Activates the holder and installs `grants`, then forks `MAIN`.
fn forked_with(home: &Home, grants: &[Grant]) -> BranchId {
    home.act(MAIN, |tx| {
        tx.set_principal(principal(HOLDER), true)?;
        tx.set_principal(principal(GRANTOR), true)?;
        grants.iter().try_for_each(|grant| tx.grant(grant))
    })
    .unwrap();
    home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap()
}

fn allows(home: &Home, branch: BranchId, reader: Reader, ability: Ability) -> bool {
    let view = home.view(branch, reader, None).unwrap();
    view.allows_on_branch(ability).unwrap()
}

#[test]
fn a_fork_keeps_a_branch_grant_bound_to_its_purpose() {
    let (home, audit) = (home(), PurposeId::new(5));
    let fork = forked_with(
        &home,
        &[on_main(&[Ability::Enter], 1, HOLDER).for_purpose(audit)],
    );
    let holder = Reader::new(principal(HOLDER));
    assert!(allows(
        &home,
        fork,
        holder.for_purpose(Some(audit)),
        Ability::Enter
    ));
    assert!(
        !allows(&home, fork, holder, Ability::Enter),
        "the copy opens nothing to a reader acting for no purpose"
    );
}

#[test]
fn a_fork_keeps_a_delegated_grant_within_its_parents_ceiling() {
    let home = home();
    let parent = on_main(&[Ability::Enter], 1, GRANTOR)
        .delegable()
        .with_ceiling(500);
    let raised = on_main(&[Ability::Enter], 2, HOLDER)
        .delegated_from(grant_id(1))
        .with_ceiling(600);
    let fork = forked_with(&home, &[parent, raised]);
    let holder = Reader::new(principal(HOLDER));
    assert!(!allows(&home, MAIN, holder, Ability::Enter));
    assert!(
        !allows(&home, fork, holder, Ability::Enter),
        "a child raising its parent's ceiling grants nothing on the fork either"
    );
}

#[test]
fn a_fork_never_receives_an_emergency_elevation() {
    let home = home();
    forked_with(&home, &[on_main(&[Ability::BreakGlass], 1, HOLDER)]);
    home.activate_break_glass(&BreakGlassRequest {
        principal: principal(HOLDER),
        branch: MAIN,
        target: GrantTarget::Branch(MAIN),
        rights: Rights::of(&[Ability::Commit]),
        purpose: None,
        ttl: std::time::Duration::from_secs(60),
        reason: BreakGlassReason::new("hotfix").unwrap(),
    })
    .unwrap();
    let holder = Reader::new(principal(HOLDER));
    assert!(allows(&home, MAIN, holder, Ability::Commit));
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    assert!(
        !allows(&home, fork, holder, Ability::Commit),
        "the elevation stays on the branch the glass was broken on"
    );
}
