//! Exhaustion cannot be reached by iterating a production Home in a test.
//! Exercise the exact transition used by the Home, with maximal row values.

use std::time::Duration;

use worth_authz::Ability;
use worth_relational::{Error, LeaseState, MAIN};
use worth_value::Timestamp;

use super::fixture::{admit, home, labelled, principal, SCOPE};

#[path = "../../src/home/leases/transition.rs"]
mod transition;

#[test]
fn neither_generation_nor_revision_can_wrap_or_saturate() {
    let (subject, holder) = (principal(1), principal(2));
    let now = Timestamp::from_unix_micros(0);
    let until = Timestamp::from_unix_micros(1);
    let replace = |generation, revision| {
        let old = LeaseState {
            subject,
            holder,
            generation,
            term: 0,
            revision,
            released: true,
            expires_at: now,
        };
        transition::acquire(Some(old), subject, holder, Some(generation), now, until)
    };
    let last = replace(u64::MAX - 1, u64::MAX - 1).unwrap();
    assert_eq!((last.generation, last.revision), (u64::MAX, u64::MAX));
    assert_eq!(replace(u64::MAX, u64::MAX), Err(Error::LeaseChanged));
    assert_eq!(replace(1, u64::MAX), Err(Error::LeaseChanged));
    assert_eq!(transition::increment(u64::MAX), Err(Error::LeaseChanged));
}

#[test]
fn an_unrelated_home_cannot_supply_a_transactions_lease_time() {
    let (owner, other) = (home(), home());
    let subject = labelled(&owner, "subject", 0);
    let actor = principal(1);
    admit(&owner, actor, SCOPE, &[Ability::Read, Ability::Write]);
    owner
        .act(MAIN, |tx| tx.set_principal(subject, true))
        .unwrap();
    let mut tx = owner.begin(MAIN, Some(actor)).unwrap();
    let ttl = Duration::from_secs(1);
    assert_eq!(
        other.acquire_lease(&mut tx, subject, actor, None, ttl),
        Err(Error::ForeignView)
    );
    let first = owner
        .acquire_lease(&mut tx, subject, actor, None, ttl)
        .unwrap();
    assert_eq!(first.generation, 1);
    owner.commit(tx, None).into_result().unwrap();
    assert_eq!(owner.next_lease_expiry().unwrap(), Some(first.expires_at));
}

#[test]
fn an_observed_assignment_requires_both_deadlines_and_the_same_revision() {
    use std::sync::Arc;
    use worth_relational::{ConflictReason, ObservationRevision};
    use worth_store::RamDisk;

    use super::fixture::{clock, open, schema};

    let time = clock();
    let home = open(&RamDisk::new(), schema(), &time);
    let subject = labelled(&home, "subject", 0);
    let actor = principal(1);
    admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    home.act(MAIN, |tx| tx.set_principal(subject, true))
        .unwrap();
    let slot = Arc::new(ObservationRevision::new("health", subject, 1));
    let prepare = |observation_until, ttl| {
        let mut tx = home.begin(MAIN, Some(actor)).unwrap();
        tx.require_observation(&slot, Timestamp::from_unix_micros(observation_until))
            .unwrap();
        home.acquire_lease(&mut tx, subject, actor, None, ttl)
            .unwrap();
        tx
    };
    let second = Duration::from_secs(1);
    let stale = Err(Error::Conflict(ConflictReason::ObservationUnavailable));
    let replaced = prepare(4_000_000, second);
    slot.advance(2).unwrap();
    assert_eq!(home.commit(replaced, None).into_result(), stale);

    let observation_expires = prepare(2_000_000, second * 2);
    let lease_expires = prepare(4_000_000, second);
    time.advance(second).unwrap();
    assert_eq!(home.commit(observation_expires, None).into_result(), stale);
    assert_eq!(
        home.commit(lease_expires, None).into_result(),
        Err(Error::LeaseChanged)
    );
    assert_eq!(home.next_lease_expiry().unwrap(), None);
    home.commit(prepare(4_000_000, second), None)
        .into_result()
        .unwrap();
    assert_eq!(
        home.next_lease_expiry().unwrap(),
        Some(Timestamp::from_unix_micros(3_000_000))
    );
}

#[test]
fn a_clock_jump_skips_an_expired_prefix_and_a_cold_wake_stays_cached() {
    use std::sync::Arc;
    use worth_store::RamDisk;
    use worth_value::ManualClock;

    use super::fixture::{open, schema, NODE};

    let disk = RamDisk::new();
    let time = Arc::new(ManualClock::new(Timestamp::from_unix_micros(-256)));
    let home = open(&disk, schema(), &time);
    let actor = principal(1);
    admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    let (subjects, _) = home
        .act(MAIN, |tx| {
            (1..=512)
                .map(|_| {
                    let id = tx.create(NODE, 0, SCOPE)?;
                    tx.set_principal(id, true)?;
                    Ok(id)
                })
                .collect::<Result<Vec<_>, Error>>()
        })
        .unwrap();
    let mut tx = home.begin(MAIN, Some(actor)).unwrap();
    for (subject, micros) in subjects.into_iter().zip(1..) {
        home.acquire_lease(&mut tx, subject, actor, None, Duration::from_micros(micros))
            .unwrap();
    }
    home.commit(tx, None).into_result().unwrap();
    let wake = || {
        home.next_lease_expiry()
            .unwrap()
            .map(Timestamp::unix_micros)
    };
    assert_eq!(wake(), Some(-255));
    time.advance(Duration::from_micros(255)).unwrap();
    assert_eq!(wake(), Some(0));
    home.checkpoint().unwrap();
    let before = home.tree_loads().unwrap();
    let media = home.store().media_counters();
    time.advance(Duration::from_micros(255)).unwrap();
    assert_eq!(wake(), Some(255));
    let cold = home.tree_loads().unwrap();
    assert!(
        (1..=8).contains(&(cold - before)),
        "one seek, got {} loads",
        cold - before
    );
    assert_eq!(wake(), Some(255));
    assert_eq!(home.tree_loads().unwrap(), cold);
    time.advance(Duration::from_micros(2)).unwrap();
    assert_eq!(wake(), None);
    assert_eq!(home.store().media_counters().since(&media).writes, 0);
}

#[test]
fn a_co_committed_suspension_cannot_publish_a_live_grant() {
    let home = home();
    let subject = labelled(&home, "subject", 0);
    let actor = principal(1);
    let holder = principal(2);
    admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    home.act(MAIN, |tx| {
        tx.set_principal(subject, true)?;
        tx.set_principal(holder, true)
    })
    .unwrap();
    let mut tx = home.begin(MAIN, Some(actor)).unwrap();
    home.acquire_lease(&mut tx, subject, holder, None, Duration::from_secs(1))
        .unwrap();
    tx.set_principal(holder, false).unwrap();
    assert!(home.commit(tx, None).into_result().is_err());
    assert_eq!(
        home.view(MAIN, actor, None)
            .unwrap()
            .lease(subject)
            .unwrap(),
        None
    );
    assert_eq!(
        home.principal_status(holder).unwrap(),
        worth_authz::PrincipalStatus::Active
    );
}

#[test]
fn a_takeover_prepared_on_a_faster_home_cannot_commit_on_another_instance() {
    use worth_relational::CommitOutcome;
    use worth_store::RamDisk;

    use super::fixture::{clock, open, schema};

    let actor = principal(1);
    let successor = principal(2);
    let ttl = Duration::from_secs(1);
    let instance = || {
        let time = clock();
        let home = open(&RamDisk::new(), schema(), &time);
        let subject = labelled(&home, "subject", 0);
        admit(&home, actor, SCOPE, &[Ability::Read, Ability::Write]);
        home.act(MAIN, |tx| {
            tx.set_principal(subject, true)?;
            tx.set_principal(successor, true)
        })
        .unwrap();
        let mut tx = home.begin(MAIN, Some(actor)).unwrap();
        let first = home
            .acquire_lease(&mut tx, subject, actor, None, ttl)
            .unwrap();
        home.commit(tx, None).into_result().unwrap();
        (home, time, first)
    };
    let (a, fast, first) = instance();
    let (b, _slow, live) = instance();
    assert_eq!(a.store().home(), b.store().home());
    assert_eq!(first, live);
    fast.advance(ttl).unwrap();
    let mut tx = a.begin(MAIN, Some(actor)).unwrap();
    let next = a
        .acquire_lease(&mut tx, first.subject, successor, Some(1), ttl)
        .unwrap();
    assert_eq!(next.generation, 2);
    assert_eq!(b.next_lease_expiry().unwrap(), Some(live.expires_at));
    let outcome = b.commit(tx, None);
    assert!(
        matches!(outcome, CommitOutcome::ProvenNoEffect(Error::ForeignView)),
        "{outcome:?}"
    );
    assert_eq!(
        b.view(MAIN, actor, None)
            .unwrap()
            .lease(live.subject)
            .unwrap(),
        Some(live)
    );
    assert_eq!(b.next_lease_expiry().unwrap(), Some(live.expires_at));
}
