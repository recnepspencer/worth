//! A right inherited through a relation is decided on the committed
//! relations, never on the ones the write itself adds or removes: an edge
//! a write creates cannot admit that write, nor can an edge it deletes
//! lift a denial from it. A diff across branches discloses each side
//! through the edges that stand on it.

use worth_authz::{Ability, BranchProtection, Grant, GrantTarget, Rights};
use worth_home::{CommitOutcome, ForkNote, Home, MergeOptions};
use worth_id::{BranchId, EntityId, ScopeKey, TableId};
use worth_relational::{DurabilityPolicy, Error, Sharing, Tx, MAIN};
use worth_value::Value;

use super::fixture::{admit, home, lifecycle, on, principal, text, LABEL, NODE, OWNS, SCOPE};

const WRITER: u64 = 50;
/// A partition the writer holds no grant on.
const FOREIGN: ScopeKey = ScopeKey::__from_raw_storage(2);

fn grant(home: &Home, slot: u64, grant: impl FnOnce(EntityId) -> Grant) {
    home.act(MAIN, |tx| {
        tx.set_principal(principal(WRITER), true)?;
        lifecycle(tx, principal(WRITER), MAIN)?;
        tx.grant(&grant(EntityId::new(TableId::new(93), slot, 0)))
    })
    .unwrap();
}

/// Two nodes in `FOREIGN`: a victim and a parent the writer may read and
/// write. (An owner and what it owns share a partition.)
fn victim_and_allowed_parent(home: &Home) -> (EntityId, EntityId) {
    let (victim, parent) = home
        .act(MAIN, |tx| {
            Ok((tx.create(NODE, 0, FOREIGN)?, tx.create(NODE, 0, FOREIGN)?))
        })
        .unwrap()
        .0;
    let rights = Rights::of(&[Ability::Read, Ability::Write]);
    grant(home, 1, |id| {
        Grant::allow(id, principal(WRITER), rights, GrantTarget::Entity(parent))
    });
    (victim, parent)
}

/// A node in `SCOPE`, which the writer may write, owned by a parent the
/// writer is denied.
fn victim_under_denied_parent(home: &Home) -> (EntityId, EntityId) {
    admit(
        home,
        principal(WRITER),
        SCOPE,
        &[Ability::Read, Ability::Write],
    );
    let (victim, parent) = (on(home, MAIN, "victim"), on(home, MAIN, "parent"));
    home.act(MAIN, |tx| tx.relate(OWNS, victim, parent))
        .unwrap();
    let rights = Rights::of(&[Ability::Read, Ability::Write]);
    grant(home, 2, |id| {
        Grant::deny(id, principal(WRITER), rights, GrantTarget::Entity(parent))
    });
    (victim, parent)
}

fn relabel(tx: &mut Tx, victim: EntityId) -> Result<(), Error> {
    tx.put(victim, LABEL, vec![text("taken over"), Value::Int(1)])
}

fn refused(outcome: &CommitOutcome) -> bool {
    matches!(outcome, CommitOutcome::ProvenNoEffect(Error::Authz(_)))
}

#[test]
fn an_edge_a_write_adds_does_not_admit_that_write() {
    let home = home();
    let (victim, parent) = victim_and_allowed_parent(&home);
    let mut tx = home.begin(MAIN, Some(principal(WRITER).into())).unwrap();
    tx.relate(OWNS, victim, parent).unwrap();
    relabel(&mut tx, victim).unwrap();
    let outcome = home.commit(tx);
    assert!(refused(&outcome), "{outcome:?}");
    home.act(MAIN, |tx| tx.relate(OWNS, victim, parent))
        .unwrap();
    let mut owned = home.begin(MAIN, Some(principal(WRITER).into())).unwrap();
    relabel(&mut owned, victim).unwrap();
    assert!(
        home.commit(owned).is_committed(),
        "once the edge is committed, the parent's grant covers the victim"
    );
}

#[test]
fn an_edge_a_write_removes_does_not_lift_a_denial_from_that_write() {
    let home = home();
    let (victim, parent) = victim_under_denied_parent(&home);
    let mut tx = home.begin(MAIN, Some(principal(WRITER).into())).unwrap();
    tx.unrelate(OWNS, victim, parent).unwrap();
    relabel(&mut tx, victim).unwrap();
    let outcome = home.commit(tx);
    assert!(refused(&outcome), "{outcome:?}");
    home.act(MAIN, |tx| tx.unrelate(OWNS, victim, parent))
        .unwrap();
    let mut freed = home.begin(MAIN, Some(principal(WRITER).into())).unwrap();
    relabel(&mut freed, victim).unwrap();
    assert!(
        home.commit(freed).is_committed(),
        "once the edge is gone, the denial no longer reaches the victim"
    );
}

/// Shares `MAIN` and lets the writer merge `fork` into it.
fn shared_main(home: &Home) -> BranchId {
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    grant(home, 3, |id| {
        let merge = Rights::of(&[Ability::Merge]);
        Grant::allow(id, principal(WRITER), merge, GrantTarget::Branch(MAIN))
    });
    grant(home, 4, |id| {
        let read = Rights::of(&[Ability::Read]);
        Grant::allow(id, principal(WRITER), read, GrantTarget::Branch(fork))
    });
    home.set_sharing(MAIN, Sharing::Shared(BranchProtection::open()), None)
        .unwrap();
    fork
}

/// Merges `fork` into `MAIN` as the writer, fast-forward or (when
/// `target_moved`) as a merge commit.
fn merge(home: &Home, fork: BranchId, target_moved: bool) -> Result<(), Error> {
    if target_moved {
        home.act(MAIN, |tx| {
            tx.create(NODE, 0, ScopeKey::__from_raw_storage(3))
        })
        .unwrap();
    }
    let options = MergeOptions {
        actor: Some(principal(WRITER)),
        ..MergeOptions::default()
    };
    home.merge_branch(MAIN, fork, &options, None).map(|_| ())
}

#[test]
fn a_merge_is_not_admitted_by_an_edge_it_brings() {
    for target_moved in [false, true] {
        let home = home();
        let (victim, parent) = victim_and_allowed_parent(&home);
        let fork = shared_main(&home);
        home.act(fork, |tx| {
            tx.relate(OWNS, victim, parent)?;
            relabel(tx, victim)
        })
        .unwrap();
        let outcome = merge(&home, fork, target_moved);
        assert!(
            matches!(outcome, Err(Error::Authz(_))),
            "target moved: {target_moved}: {outcome:?}"
        );
    }
}

#[test]
fn a_merge_does_not_lift_a_denial_by_an_edge_it_removes() {
    for target_moved in [false, true] {
        let home = home();
        let (victim, parent) = victim_under_denied_parent(&home);
        let fork = shared_main(&home);
        home.act(fork, |tx| {
            tx.unrelate(OWNS, victim, parent)?;
            relabel(tx, victim)
        })
        .unwrap();
        let outcome = merge(&home, fork, target_moved);
        assert!(
            matches!(outcome, Err(Error::Authz(_))),
            "target moved: {target_moved}: {outcome:?}"
        );
    }
}

#[test]
fn a_diff_across_branches_discloses_each_side_through_its_own_edges() {
    let home = home();
    let (victim, parent) = victim_and_allowed_parent(&home);
    home.act(MAIN, |tx| relabel(tx, victim)).unwrap();
    let there = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(MAIN, |tx| {
        tx.relate(OWNS, victim, parent)?;
        tx.put(victim, LABEL, vec![text("owned"), Value::Int(2)])
    })
    .unwrap();
    let reader = principal(WRITER);
    let here = home.view(MAIN, reader, None).unwrap();
    let elsewhere = home.view(there, reader, None).unwrap();
    let relabelled: Vec<_> = (here.diff_from(&elsewhere).unwrap().into_iter())
        .filter(|diff| diff.entity == victim && diff.aspect == LABEL)
        .map(|diff| (diff.before.is_some(), diff.after.is_some()))
        .collect();
    assert_eq!(
        relabelled,
        [(false, true)],
        "the victim inherits its parent's read only where the edge stands, \
         so its label there is not told through the edge here"
    );
}

#[test]
fn an_ownership_edge_confined_to_a_fork_grants_no_home_lease_rights() {
    let home = home();
    let (subject, parent) = victim_and_allowed_parent(&home);
    let actor = principal(WRITER);
    let controller = principal(1);
    admit(&home, controller, FOREIGN, &[Ability::Read, Ability::Write]);
    home.act(MAIN, |tx| tx.set_principal(subject, true))
        .unwrap();
    let mut tx = home.begin(MAIN, Some(controller.into())).unwrap();
    let ttl = std::time::Duration::from_secs(1);
    let grant = home
        .acquire_lease(&mut tx, subject, controller, None, ttl)
        .unwrap();
    home.commit(tx).into_result().unwrap();

    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(MAIN, |tx| lifecycle(tx, actor, fork)).unwrap();
    home.act(fork, |tx| tx.relate(OWNS, subject, parent))
        .unwrap();
    let mut tx = home.begin(fork, Some(actor.into())).unwrap();
    assert!(tx.permits(Ability::Write, subject).unwrap());
    assert_eq!(
        tx.view().unwrap().lease(subject),
        Err(Error::UnknownEntity(subject))
    );
    assert_eq!(
        tx.release_lease(subject, 1),
        Err(Error::UnknownEntity(subject))
    );

    // Move the edge to MAIN alone. The same fork reader can now inspect.
    home.act(fork, |tx| tx.unrelate(OWNS, subject, parent))
        .unwrap();
    home.act(MAIN, |tx| tx.relate(OWNS, subject, parent))
        .unwrap();
    let view = home.view(fork, actor, None).unwrap();
    assert!(!view.exists(subject).unwrap());
    assert_eq!(view.lease(subject).unwrap(), Some(grant));
}
