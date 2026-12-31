//! Worker waits stay accurate at both ends of the timestamp range:
//! pre-epoch clocks drain due work without stalling, and wakes past
//! `Timestamp::MAX` do not collapse to an immediate spin.
use super::{notify, opened, Notice};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use worth_query_decl::Timestamp;
use worth_query_open::ManualClock;
use worth_query_ops::DriverOutcome;

#[test]
fn drain_due_returns_and_waits_at_timestamp_max() {
    let time = Arc::new(ManualClock::new(Timestamp::MAX));
    let (home, _session) = opened(&time);
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_error(|error| panic!("{error}"))
        .build()
        .unwrap();
    assert_eq!(worker.drain_due().unwrap(), 0);
    assert_eq!(
        worker.wake_in(Timestamp::MAX),
        Some(Duration::from_secs(60)),
        "maintenance past Timestamp::MAX waits a minute instead of spinning"
    );
}

#[test]
fn drain_due_services_all_due_effects_on_a_pre_epoch_clock() {
    let before_epoch = Timestamp::from_unix_micros(-1_000_000);
    let time = Arc::new(ManualClock::new(before_epoch));
    let (home, session) = opened(&time);
    notify(&session, 1);
    notify(&session, 2);
    let (sent, received) = mpsc::channel();
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .on_effect::<Notice>(move |_, notice| {
            sent.send(notice.ticket).unwrap();
            Ok(DriverOutcome::Completed)
        })
        .on_error(|error| panic!("{error}"))
        .build()
        .unwrap();
    assert_eq!(
        worker.drain_due().unwrap(),
        2,
        "every due effect drains on a pre-epoch clock"
    );
    assert_eq!(
        [received.try_recv().unwrap(), received.try_recv().unwrap()],
        [1, 2]
    );
    assert_eq!(
        worker.wake_in(before_epoch),
        Some(Duration::from_secs(60)),
        "next wait is measured from tick zero, not inflated by |now|"
    );
}
