//! A source not reconciled to the program's floors merges only for the
//! program's transition ability, so its conflicts are told to no one else.
use super::floor::protected;
use super::{
    admit, clock, insert, open, principal, setup, Ability, EntityId, Error, Home, RamDisk, Value,
    MAIN, PRICE, SCOPE,
};
use worth_authz::{Grant, GrantTarget, Rights};
use worth_home::{ForkNote, MergeOptions};
use worth_id::BranchId;
use worth_relational::DurabilityPolicy;

const ACTOR: u64 = 1;

fn grant(home: &Home, abilities: &[Ability]) {
    home.act(MAIN, |tx| {
        tx.grant(&Grant::allow(
            principal(88),
            principal(ACTOR),
            Rights::of(abilities),
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
}

fn price(home: &Home, branch: BranchId, row: EntityId, value: i64) {
    home.act(branch, |tx| tx.put(row, PRICE, vec![Value::Int(value)]))
        .unwrap();
}

/// A row both MAIN and an unreconciled fork changed, reopened under floors.
fn conflicted(disk: &RamDisk) -> (Home, BranchId) {
    let (old, owner) = setup(disk);
    admit(
        &old,
        principal(ACTOR),
        SCOPE,
        &[Ability::Read, Ability::Write],
    );
    grant(&old, &[Ability::Merge]);
    let row = old.act(MAIN, |tx| insert(tx, owner, 7, 1)).unwrap().0;
    let fork = old
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    price(&old, fork, row, 2);
    price(&old, MAIN, row, 3);
    drop(old);
    (open(disk, protected(), &clock()), fork)
}

#[test]
fn conflicts_of_an_unreconciled_source_are_told_only_to_its_transition_ability() {
    let (home, fork) = conflicted(&RamDisk::new());
    let options = MergeOptions {
        actor: Some(principal(ACTOR)),
        ..MergeOptions::default()
    };
    let refused = home.merge_branch(MAIN, fork, &options, None);
    assert!(
        matches!(
            refused,
            Err(Error::Authz(worth_authz::Error::MissingRight {
                ability: Ability::Approve,
                ..
            }))
        ),
        "{refused:?}"
    );
    // The one grant row, now holding the transition ability too.
    grant(&home, &[Ability::Merge, Ability::Approve]);
    let told = home.merge_branch(MAIN, fork, &options, None);
    assert!(
        matches!(told, Err(Error::MergeConflicts { conflicts: 1 })),
        "{told:?}"
    );
}
