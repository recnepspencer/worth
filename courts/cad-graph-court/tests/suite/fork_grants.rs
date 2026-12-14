//! Branch grants across forks: a fork copies its source's branch grants,
//! domain abilities included, and a grant delegated on the source still
//! stands on the source and on every fork or gesture opened from it, its
//! parent found on its own target rather than by an id copies share.

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::ForkNote;
use worth_id::{BranchId, EntityId, TableId};
use worth_relational::{DurabilityPolicy, Error, MAIN};
use worth_value::Value;

use super::part_graph::{blank, Parts, ADMIN, SHAPE, TRANSITION};

const OPERATOR: EntityId = EntityId::new(TableId::new(88), 1, 0);

fn grant_id(slot: u64) -> EntityId {
    EntityId::new(TableId::new(87), slot, 0)
}

/// `ADMIN` holds the transition ability on `MAIN`, delegably; `OPERATOR`
/// holds it delegated from that grant.
fn delegate(parts: &Parts) {
    let transition = Rights::of(&[TRANSITION, Ability::Read]);
    let on_main = GrantTarget::Branch(MAIN);
    parts.act(|tx| {
        tx.set_principal(OPERATOR, true)?;
        tx.grant(&Grant::allow(grant_id(1), ADMIN, transition, on_main).delegable())?;
        let delegated = Grant::allow(grant_id(2), OPERATOR, transition, on_main);
        tx.grant(&delegated.delegated_from(grant_id(1)))
    });
}

/// Whether `who` may run a program transition on `branch`.
fn transitions(parts: &Parts, who: EntityId, branch: BranchId, target: EntityId) -> bool {
    let ran = parts
        .home
        .with_program_transition(who, branch, |tx| tx.put(target, SHAPE, vec![Value::Int(7)]));
    match ran {
        Ok(_) => true,
        Err(Error::Authz(_)) => false,
        Err(other) => panic!("a transition failed for another reason: {other:?}"),
    }
}

#[test]
fn a_delegated_branch_grant_stands_on_its_source_and_on_every_fork_of_it() {
    let parts = Parts::new(blank());
    let target = parts.parts(1)[0];
    delegate(&parts);
    assert!(transitions(&parts, OPERATOR, MAIN, target));
    let fork = parts
        .home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    assert!(
        transitions(&parts, OPERATOR, MAIN, target),
        "the source keeps it"
    );
    assert!(
        transitions(&parts, OPERATOR, fork, target),
        "the fork copies it"
    );
    let gesture = parts.home.begin_gesture(fork, None).unwrap();
    assert!(
        transitions(&parts, OPERATOR, gesture, target),
        "a gesture copies it"
    );
    assert!(
        transitions(&parts, OPERATOR, MAIN, target),
        "still on the source"
    );
}

#[test]
fn a_fork_inherits_the_domain_abilities_its_source_grants() {
    let parts = Parts::new(blank());
    let target = parts.parts(1)[0];
    parts.act(|tx| {
        tx.grant(&Grant::allow(
            grant_id(3),
            ADMIN,
            Rights::of(&[TRANSITION]),
            GrantTarget::Branch(MAIN),
        ))
    });
    let fork = parts
        .home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    assert!(transitions(&parts, ADMIN, fork, target));
    assert!(
        !transitions(&parts, OPERATOR, fork, target),
        "and grants no one else"
    );
}
