//! Live subscriptions wake only on changes the audience can observe, and
//! a change whose observability cannot be decided leaves the subscriber
//! lagged rather than delivered; idempotent actions, global records and
//! volatile channels behave as declared.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{ForkNote, Home, HomeConfig};
use worth_id::{EntityId, HomeId, ScopeKey, TableId};
use worth_relational::{Error, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::{Clock, ManualClock, MonotonicInstant, Timestamp, Value};

use super::fixture::{admit, home, labelled, principal, schema, text, told, LABEL, NODE, SCOPE};

fn woken(subscription: &worth_home::Subscription) -> Arc<AtomicUsize> {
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
        let node = tx.create(NODE, 0, ScopeKey::__from_raw_storage(2))?;
        tx.put(node, LABEL, vec![text("hidden"), Value::Int(1)])
    })
    .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    labelled(&home, "visible", 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    let (changes, missed) = told(&subscription);
    assert_eq!((changes.len(), missed), (1, 0));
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
    failed_clock(1, true);
}

#[test]
fn a_narrowed_in_range_edit_wakes_for_resync_when_the_clock_fails() {
    failed_clock(15, false);
}

fn failed_clock(rank: i64, expired: bool) {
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
    // Neither sibling can decide access without the clock. Both must
    // wake for resync without revealing whether the key was in range.
    let range = home
        .subscribe_range(MAIN, reader, LABEL, 1, (10, 20))
        .unwrap();
    let narrowed = range.share().unwrap();
    narrowed
        .narrow(worth_relational::WatchFootprint::new().with(NODE, LABEL))
        .unwrap();
    let range_calls = woken(&range);
    let narrowed_calls = woken(&narrowed);
    if expired {
        clock.time.advance(Duration::from_secs(5)).unwrap();
    }
    clock.failing.store(true, Ordering::SeqCst);
    labelled(&home, "while undecidable", rank);
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "woken to resynchronize");
    let observed = [
        range_calls.load(Ordering::SeqCst) as u64,
        narrowed_calls.load(Ordering::SeqCst) as u64,
        range.poll().unwrap().lagged,
        narrowed.poll().unwrap().lagged,
    ];
    assert_eq!(observed, [1, 1, 2, 3]);
    assert_eq!(
        observed.as_slice(),
        super::formal_vectors::live_vector("clockVector")
    );
    let (changes, missed) = told(&subscription);
    assert!(changes.is_empty(), "the undecided reader is told nothing");
    assert_eq!(
        missed, 2,
        "the undecided commit and the undecidable posture are both missed"
    );
    clock.failing.store(false, Ordering::SeqCst);
    if !expired {
        clock.time.advance(Duration::from_secs(5)).unwrap();
    }
    labelled(&home, "still expired", 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    let (changes, missed) = told(&subscription);
    assert!(changes.is_empty());
    assert_eq!(missed, 1, "the lapsed posture, decided at last, moved");
    let (changes, missed) = told(&subscription);
    assert!(changes.is_empty() && missed == 0);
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
        .fork(
            MAIN,
            worth_relational::DurabilityPolicy::PowerLossDurable,
            ForkNote::Name("holder".to_owned()),
        )
        .unwrap();
    for refused in [
        home.act(fork, |tx| tx.set_principal(holder, true)),
        home.act(fork, |tx| tx.put_record(record, vec![text("changed")])),
    ] {
        assert!(matches!(refused, Err(Error::EffectPosture { branch }) if branch == fork));
    }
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
        .fork(
            MAIN,
            worth_relational::DurabilityPolicy::PowerLossDurable,
            ForkNote::None,
        )
        .unwrap();
    home.act(fork, |tx| tx.reference_record(holder, record))
        .unwrap();
    home.act(fork, |tx| tx.unreference_record(holder, record))
        .unwrap();
    let mut deletion = home.begin(MAIN, None).unwrap();
    deletion.delete_record(record).unwrap();
    home.act(fork, |tx| tx.reference_record(holder, record))
        .unwrap();
    assert!(
        matches!(
            home.commit(deletion),
            worth_home::CommitOutcome::ProvenNoEffect(Error::Conflict(_))
        ),
        "the deletion read no reference; one was taken since"
    );
    home.act(fork, |tx| tx.unreference_record(holder, record))
        .unwrap();
    home.act(MAIN, |tx| tx.delete_record(record)).unwrap();
}

#[test]
fn a_home_records_snapshot_reads_one_root_without_a_transaction() {
    let home = home();
    let record = EntityId::new(TableId::new(70), 3, 0);
    home.act(MAIN, |tx| tx.put_record(record, vec![text("first")]))
        .unwrap();
    let before = home.home_records().unwrap();
    home.act(MAIN, |tx| tx.put_record(record, vec![text("second")]))
        .unwrap();
    assert_eq!(
        before.get(record).unwrap(),
        Some(vec![text("first")]),
        "a snapshot keeps the root it was taken on"
    );
    assert_eq!(
        home.home_records().unwrap().get(record).unwrap(),
        Some(vec![text("second")])
    );
    let absent = EntityId::new(TableId::new(70), 4, 0);
    assert_eq!(home.home_records().unwrap().get(absent).unwrap(), None);
}

#[test]
fn denied_entry_suppresses_both_the_branch_notice_and_its_wake() {
    let home = home();
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let subscription = home.subscribe(MAIN, reader).unwrap();
    let deny = Grant::deny(
        EntityId::new(TableId::new(91), 77, 0),
        reader,
        Rights::of(&[Ability::Enter]),
        GrantTarget::Branch(MAIN),
    );
    home.act(MAIN, |tx| tx.grant(&deny)).unwrap();
    assert_eq!(told(&subscription), (vec![], 1));
    let wakes = woken(&subscription);
    let parent = labelled(&home, "parent", 1);
    let child = labelled(&home, "child", 2);
    home.act(MAIN, |tx| tx.relate(super::fixture::OWNS, child, parent))
        .unwrap();
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    assert_eq!(told(&subscription), (vec![], 0));
}

#[test]
fn transaction_and_live_windows_report_independent_gaps() {
    use super::fixture::{clock, config};
    let policy = worth_home::DeliveryPolicy {
        live_capacity: 2.try_into().unwrap(),
        transactions: std::num::NonZeroUsize::MIN,
        ..Default::default()
    };
    let (home, _) = Home::open(
        RamMedia::new(&RamDisk::new()),
        schema(),
        config(&clock()).delivery(policy),
    )
    .unwrap();
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let watch = home.subscribe(MAIN, reader).unwrap();
    let events = home.subscribe_transactions().unwrap();
    for name in ["one", "two", "three"] {
        labelled(&home, name, 1);
    }
    let (changes, lost) = told(&watch);
    let (transactions, missed) = events.poll().unwrap();
    assert_eq!((changes.len(), lost), (0, 1));
    assert_eq!((transactions.len(), missed), (0, 2));
    let (transactions, missed) = events.poll().unwrap();
    assert_eq!((transactions.len(), missed), (1, 0));
    assert_eq!(transactions[0].lsn, home.last_lsn().get());
}
