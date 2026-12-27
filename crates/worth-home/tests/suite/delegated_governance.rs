//! A principal's own governance change is judged when its transaction
//! begins and again at the instant it seals: a parent grant lapsing in
//! between refuses it with nothing landed. A transaction writing nothing
//! but such changes writes no branch, so it needs no commit right there;
//! one that also writes a row still does. A row's protection governs home
//! rows only as `MAIN`'s head holds it, never as a fork does, and a row of
//! the principal table is never a group, registered or not.

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{ForkNote, Home};
use worth_id::{EntityId, TableId};
use worth_relational::{DelegatedChange, DurabilityPolicy, Error, Schema, Sharing, MAIN};
use worth_store::RamDisk;
use worth_value::Timestamp;

use super::fixture::{admit, clock, label, labelled, listed, open, principal, schema, NODE, SCOPE};

const PARENT: EntityId = EntityId::new(TableId::new(95), 1, 0);
const CHILD: EntityId = EntityId::new(TableId::new(95), 2, 0);

/// When the delegator's parent grant lapses: one second after the clock
/// starts.
const EXPIRES: Timestamp = Timestamp::from_unix_micros(2_000_000);

/// The delegator's delegable read on `SCOPE`, lapsing at `expires`.
fn parent(delegator: EntityId, expires: Timestamp) -> Grant {
    let read = Rights::of(&[Ability::Read]);
    Grant::allow(PARENT, delegator, read, GrantTarget::Scope(SCOPE))
        .delegable()
        .expiring_at(expires)
}

fn child(delegate: EntityId) -> DelegatedChange {
    let read = Rights::of(&[Ability::Read]);
    let grant = Grant::allow(CHILD, delegate, read, GrantTarget::Scope(SCOPE));
    DelegatedChange::Delegate(grant.delegated_from(PARENT).expiring_at(EXPIRES))
}

/// A home where `delegator` holds `parent` and `MAIN` forbids direct
/// writes, with its clock.
fn delegating() -> (Home, std::sync::Arc<worth_value::ManualClock>, EntityId) {
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    let delegator = principal(1);
    admit(&home, delegator, SCOPE, &[]);
    home.act(MAIN, |tx| tx.grant(&parent(delegator, EXPIRES)))
        .unwrap();
    let protection = worth_authz::BranchProtection::open().forbid_direct_writes();
    home.set_sharing(MAIN, Sharing::Shared(protection), None)
        .unwrap();
    (home, clock, delegator)
}

fn granted(home: &Home) -> bool {
    listed(home, GrantTarget::Scope(SCOPE))
        .iter()
        .any(|grant| grant.id() == CHILD)
}

#[test]
fn a_governance_change_alone_needs_no_commit_on_a_protected_branch() {
    let (home, _, delegator) = delegating();
    let mut tx = home.begin(MAIN, Some(delegator.into())).unwrap();
    tx.govern(child(principal(2))).unwrap();
    home.commit(tx).into_result().unwrap();
    assert!(granted(&home));
}

#[test]
fn a_governance_change_beside_a_row_write_still_needs_the_branch() {
    let (home, _, delegator) = delegating();
    let mut tx = home.begin(MAIN, Some(delegator.into())).unwrap();
    tx.govern(child(principal(2))).unwrap();
    label(&mut tx, "smuggled", 1);
    let refused = home.commit(tx).into_result();
    assert!(matches!(refused, Err(Error::Authz(_))), "{refused:?}");
    assert!(!granted(&home), "nothing landed");
}

#[test]
fn a_parent_lapsing_between_begin_and_seal_refuses_the_delegation() {
    let (home, clock, delegator) = delegating();
    let mut tx = home.begin(MAIN, Some(delegator.into())).unwrap();
    tx.govern(child(principal(2))).unwrap();
    clock.advance(std::time::Duration::from_secs(2)).unwrap();
    let refused = home.commit(tx).into_result();
    assert!(
        matches!(
            refused,
            Err(Error::Authz(worth_authz::Error::MissingRight {
                ability: Ability::Protect,
                ..
            }))
        ),
        "{refused:?}"
    );
    assert!(!granted(&home), "nothing landed");
}

#[test]
fn a_rows_protection_revokes_its_grants_from_main_alone() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let protector = principal(1);
    admit(&home, protector, SCOPE, &[Ability::Read, Ability::Protect]);
    let target = GrantTarget::Entity(labelled(&home, "guarded", 1));
    let read = Rights::of(&[Ability::Read]);
    home.act(MAIN, |tx| {
        tx.grant(&Grant::allow(CHILD, principal(2), read, target))
    })
    .unwrap();
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let revoke = DelegatedChange::Revoke {
        target,
        grant: CHILD,
    };
    let mut on_fork = home.begin(fork, Some(protector.into())).unwrap();
    let refused = on_fork.govern(revoke);
    assert!(
        matches!(
            refused,
            Err(Error::Authz(worth_authz::Error::MissingRight {
                ability: Ability::Protect,
                ..
            }))
        ),
        "{refused:?}"
    );
    let mut on_main = home.begin(MAIN, Some(protector.into())).unwrap();
    on_main.govern(revoke).unwrap();
    home.commit(on_main).into_result().unwrap();
    assert!(listed(&home, target).is_empty());
}

/// A protector of `SCOPE` making a fresh `NODE` row on `MAIN` a group it
/// joins, under `schema`.
fn joins_a_node_row(schema: Schema) -> Result<(), Error> {
    let home = open(&RamDisk::new(), schema, &clock());
    let protector = principal(1);
    admit(&home, protector, SCOPE, &[Ability::Read, Ability::Protect]);
    let (group, _) = home.act(MAIN, |tx| tx.create(NODE, 0, SCOPE)).unwrap();
    let mut tx = home.begin(MAIN, Some(protector.into())).unwrap();
    tx.govern(DelegatedChange::AddMember {
        member: protector,
        group,
    })
}

#[test]
fn an_unregistered_row_of_the_principal_table_is_no_group() {
    let undeclared = Schema::builder().principals(NODE).build();
    assert!(matches!(undeclared, Err(Error::UnknownTable(NODE))));
    let nodes = || Schema::builder().table(NODE);
    joins_a_node_row(nodes().build().unwrap()).unwrap();
    let refused = joins_a_node_row(nodes().principals(NODE).build().unwrap());
    assert!(
        matches!(
            refused,
            Err(Error::Authz(worth_authz::Error::MissingRight {
                ability: Ability::Protect,
                ..
            }))
        ),
        "{refused:?}"
    );
}
