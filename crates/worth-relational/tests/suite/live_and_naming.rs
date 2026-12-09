//! Live subscriptions wake only on changes the audience can observe, and
//! a change whose observability cannot be decided leaves the subscriber
//! lagged rather than delivered; persistent names keep lineage through
//! splits and merges; idempotent actions, global records and volatile
//! channels behave as declared.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_id::{EntityId, HomeId, ScopeKey, TableId};
use worth_relational::{Error, Home, HomeConfig, LineageOp, NameInput, NamingBatch, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::{Clock, ManualClock, MonotonicInstant, Timestamp, Value};

use super::fixture::{admit, home, label, labelled, principal, schema, text, LABEL, NODE, SCOPE};

fn woken(subscription: &worth_relational::Subscription) -> Arc<AtomicUsize> {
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
fn a_commit_touching_only_hidden_rows_wakes_no_subscriber() {
    let home = home();
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let subscription = home.subscribe(MAIN, reader).unwrap();
    let wakes = woken(&subscription);
    home.act(MAIN, |tx| {
        let node = tx.create(NODE, 0, ScopeKey::new(2))?;
        tx.put(node, LABEL, vec![text("hidden"), Value::Int(1)])
    })
    .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    let node = labelled(&home, "visible", 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    let (changes, missed) = subscription.poll().unwrap();
    assert_eq!(missed, 0);
    assert!(changes[0].rows.iter().all(|row| row.entity() == node));
}

#[test]
fn a_range_subscription_wakes_only_for_values_in_its_range() {
    let home = home();
    let reader = principal(2);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let subscription = home
        .subscribe_range(MAIN, reader, LABEL, 1, (10, 20))
        .unwrap();
    let wakes = woken(&subscription);
    labelled(&home, "low", 5);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    labelled(&home, "inside", 15);
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
}

/// A wall clock that fails while `failing` is set.
struct FailingClock {
    time: ManualClock,
    failing: AtomicBool,
}

impl Clock for FailingClock {
    fn monotonic(&self) -> MonotonicInstant {
        self.time.monotonic()
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        if self.failing.load(Ordering::SeqCst) {
            return Err(worth_value::Error::OutOfRange { what: "wall clock" });
        }
        self.time.wall()
    }
}

#[test]
fn a_change_whose_audience_cannot_be_decided_is_not_delivered() {
    let clock = Arc::new(FailingClock {
        time: ManualClock::new(Timestamp::from_unix_micros(1_000_000)),
        failing: AtomicBool::new(false),
    });
    let config = HomeConfig::new(HomeId::from_bytes([9; 16]), clock.clone());
    let home = Home::open(RamMedia::new(&RamDisk::new()), schema(), config)
        .unwrap()
        .0;
    let reader = principal(3);
    let grant = Grant::allow(
        EntityId::new(TableId::new(91), 1, 0),
        reader,
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(SCOPE),
    )
    .expiring_at(Timestamp::from_unix_micros(2_000_000));
    home.act(MAIN, |tx| {
        tx.set_principal(reader, true)?;
        tx.grant(&grant)
    })
    .unwrap();
    let subscription = home.subscribe(MAIN, reader).unwrap();
    let wakes = woken(&subscription);
    clock.time.advance(Duration::from_secs(5)).unwrap();
    clock.failing.store(true, Ordering::SeqCst);
    labelled(&home, "after expiry", 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "woken to resynchronize");
    let (changes, missed) = subscription.poll().unwrap();
    assert!(changes.is_empty(), "the expired reader is told nothing");
    assert_eq!(missed, 1, "the undecided commit is reported missed");
    clock.failing.store(false, Ordering::SeqCst);
    labelled(&home, "still expired", 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    let (changes, missed) = subscription.poll().unwrap();
    assert!(changes.is_empty() && missed == 0);
}

#[test]
fn split_and_merge_keep_name_lineage() {
    let home = home();
    let node = labelled(&home, "named", 1);
    let names = home
        .act(MAIN, |tx| {
            let mut batch = NamingBatch::new();
            let created = batch.create(node, 1);
            let split = batch.split(
                NameInput::Minted {
                    op: created,
                    part: 0,
                },
                2,
            );
            batch.merge(
                &[
                    NameInput::Minted { op: split, part: 0 },
                    NameInput::Minted { op: split, part: 1 },
                ],
                node,
            );
            tx.name(&batch)
        })
        .unwrap()
        .0;
    let mut tx = home.begin(MAIN).unwrap();
    let merged = tx.lineage(names[2][0]).unwrap();
    assert_eq!(merged.op(), LineageOp::Merge);
    assert_eq!(merged.parents(), &names[1][..]);
    assert!(!tx.lineage(names[0][0]).unwrap().is_live());
}

#[test]
fn naming_results_do_not_depend_on_batch_order() {
    let home = home();
    let node = labelled(&home, "named", 1);
    let forward = home
        .fork(MAIN, worth_relational::DurabilityPolicy::PowerLossDurable)
        .unwrap();
    let backward = home
        .fork(MAIN, worth_relational::DurabilityPolicy::PowerLossDurable)
        .unwrap();
    let mint = |branch, reversed: bool| {
        home.act(branch, |tx| {
            let mut batch = NamingBatch::new();
            let ops = if reversed { [2, 1] } else { [1, 2] };
            let made: Vec<usize> = ops.iter().map(|d| batch.create(node, *d)).collect();
            let mut names = tx.name(&batch)?;
            if reversed {
                names.reverse();
            }
            Ok((made.len(), names))
        })
        .unwrap()
        .0
         .1
    };
    assert_eq!(mint(forward, false), mint(backward, true));
}

#[test]
fn an_idempotent_action_runs_once_per_key() {
    let home = home();
    let runs = AtomicUsize::new(0);
    for _ in 0..2 {
        home.act_once(MAIN, [4; 32], |tx| {
            runs.fetch_add(1, Ordering::SeqCst);
            Ok(label(tx, "once", 1))
        })
        .unwrap();
    }
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[test]
fn a_global_record_cannot_be_deleted_while_a_branch_references_it() {
    let home = home();
    let record = EntityId::new(TableId::new(70), 1, 0);
    home.act(MAIN, |tx| {
        tx.put_record(record, vec![text("shared")])?;
        Ok(())
    })
    .unwrap();
    let holder = labelled(&home, "holder", 1);
    let fork = home
        .fork(MAIN, worth_relational::DurabilityPolicy::PowerLossDurable)
        .unwrap();
    home.act(fork, |tx| tx.reference_record(holder, record))
        .unwrap();
    assert!(matches!(
        home.act(MAIN, |tx| tx.delete_record(record)),
        Err(Error::StillReferencedByBranches { branches: 1, .. })
    ));
    home.act(fork, |tx| {
        tx.unreference_record(holder, record)?;
        Ok(())
    })
    .unwrap();
    home.act(MAIN, |tx| tx.delete_record(record)).unwrap();
}

#[test]
fn deleting_a_record_conflicts_with_a_racing_repeat_reference() {
    let home = home();
    let record = EntityId::new(TableId::new(70), 2, 0);
    home.act(MAIN, |tx| tx.put_record(record, vec![text("shared")]))
        .unwrap();
    let holder = labelled(&home, "holder", 1);
    let fork = home
        .fork(MAIN, worth_relational::DurabilityPolicy::PowerLossDurable)
        .unwrap();
    home.act(fork, |tx| tx.reference_record(holder, record))
        .unwrap();
    home.act(fork, |tx| tx.unreference_record(holder, record))
        .unwrap();
    let mut deletion = home.begin(MAIN).unwrap();
    deletion.delete_record(record).unwrap();
    home.act(fork, |tx| tx.reference_record(holder, record))
        .unwrap();
    assert!(
        matches!(
            home.commit(deletion),
            worth_relational::CommitOutcome::ProvenNoEffect(Error::Conflict(_))
        ),
        "the deletion read no reference; one was taken since"
    );
    home.act(fork, |tx| tx.unreference_record(holder, record))
        .unwrap();
    home.act(MAIN, |tx| tx.delete_record(record)).unwrap();
}

#[test]
fn volatile_observations_are_shared_but_not_durable() {
    let disk = worth_store::RamDisk::new();
    let clock = super::fixture::clock();
    let home = super::fixture::open(&disk, super::fixture::schema(), &clock);
    let channel = EntityId::new(TableId::new(80), 1, 0);
    home.observe(channel, LABEL, Some(vec![Value::Int(3)]))
        .unwrap();
    assert_eq!(
        home.observed(channel, LABEL).unwrap(),
        Some(vec![Value::Int(3)])
    );
    drop(home);
    let reopened = super::fixture::open(&disk, super::fixture::schema(), &clock);
    assert_eq!(reopened.observed(channel, LABEL).unwrap(), None);
}
