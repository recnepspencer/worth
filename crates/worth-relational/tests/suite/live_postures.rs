//! A live subscription follows its audience's authority, not only its
//! rows: a revocation that writes no row of the branch still wakes it and
//! leaves it lagged, a grant to someone else leaves it be, and a grant
//! window lapsing with no commit at all is found at the instant
//! `next_posture_boundary` named.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_id::{EntityId, TableId};
use worth_relational::{Subscription, MAIN};
use worth_store::RamDisk;
use worth_value::Timestamp;

use super::fixture::{admit, clock, home, open, principal, schema, SCOPE};

fn woken(subscription: &Subscription) -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    subscription
        .on_dirty(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    count
}

#[test]
fn a_revocation_writing_no_row_wakes_the_subscription_lagged() {
    let home = home();
    let reader = principal(3);
    let grant = admit(&home, reader, SCOPE, &[Ability::Read]);
    let subscription = home.subscribe(MAIN, reader).unwrap();
    let wakes = woken(&subscription);
    assert_eq!(subscription.poll().unwrap(), (Vec::new(), 0));
    home.act(MAIN, |tx| tx.revoke(GrantTarget::Scope(SCOPE), grant))
        .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "woken by the revocation");
    let (changes, missed) = subscription.poll().unwrap();
    assert!(changes.is_empty());
    assert_eq!(missed, 1, "resynchronizes under the new authority");
    assert_eq!(subscription.poll().unwrap(), (Vec::new(), 0));
}

#[test]
fn authority_reaching_someone_else_leaves_the_subscription_be() {
    let home = home();
    let reader = principal(3);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let subscription = home.subscribe(MAIN, reader).unwrap();
    let wakes = woken(&subscription);
    admit(&home, principal(4), SCOPE, &[Ability::Read]);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    assert_eq!(subscription.poll().unwrap(), (Vec::new(), 0));
}

#[test]
fn a_grant_lapsing_with_no_commit_is_found_at_its_boundary() {
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    let reader = principal(3);
    let lapses = Timestamp::from_unix_micros(2_000_000);
    admit(&home, reader, SCOPE, &[]);
    let grant = Grant::allow(
        EntityId::new(TableId::new(91), 77, 0),
        reader,
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(SCOPE),
    )
    .expiring_at(lapses);
    home.act(MAIN, |tx| tx.grant(&grant)).unwrap();
    let subscription = home.subscribe(MAIN, reader).unwrap();
    assert_eq!(subscription.next_posture_boundary().unwrap(), Some(lapses));
    assert_eq!(
        home.next_posture_boundary(MAIN, principal(4)).unwrap(),
        None,
        "another principal's window is not its boundary"
    );
    clock.advance(Duration::from_millis(500)).unwrap();
    assert_eq!(subscription.poll().unwrap(), (Vec::new(), 0));
    clock.advance(Duration::from_millis(500)).unwrap();
    let (changes, missed) = subscription.poll().unwrap();
    assert!(changes.is_empty());
    assert_eq!(missed, 1, "the lapse moved the posture with no commit");
    assert_eq!(subscription.next_posture_boundary().unwrap(), None);
    assert_eq!(subscription.poll().unwrap(), (Vec::new(), 0));
}
