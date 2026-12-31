use super::{
    clock, notify, opened, opened_with_hooks, schedule, Error, File, Home, Notice, Notify,
    NotifyScheduleMode, Ops, OpsHooks,
};
use crate::suite::lean_vectors::{definition, numbers};
use std::sync::{mpsc, Barrier};
use std::time::Duration;
use worth_query_ops::{DriverOutcome, EffectState, HomeWorker, HomeWorkerBuilder, OpsHome};

fn register(home: &Home<Ops>) -> Result<HomeWorker<'static, Ops>, Error> {
    HomeWorkerBuilder::new(home).on_schedule::<File>().build()
}

#[test]
fn concurrent_claims_have_one_owner_until_drop() {
    let (home, _) = opened(&clock());
    let ready = Barrier::new(2);
    let claim = || {
        ready.wait();
        register(&home)
    };
    // Hold both results across the join so a late contender cannot win
    // after an earlier winner has already released its slot.
    let (a, b) = std::thread::scope(|scope| {
        let other = scope.spawn(claim);
        (claim(), other.join().unwrap())
    });
    let (winner, error) = match (a, b) {
        (Ok(winner), Err(error)) | (Err(error), Ok(winner)) => (winner, error),
        _ => panic!("expected exactly one owner"),
    };
    assert_eq!(error.code(), "HOST_UNSUPPORTED");
    drop(HomeWorkerBuilder::new(&home).build().unwrap());
    assert!(register(&home).is_err());
    drop(winner);
    assert!(register(&home).is_ok());
}

#[test]
fn an_unwinding_manual_step_releases_the_registration() {
    let time = clock();
    let hooks = OpsHooks::default();
    let ((home, session), _) = opened_with_hooks(&time, hooks.clone());
    schedule(&session);
    time.advance(Duration::from_secs(1)).unwrap();
    *hooks.notify_schedule.lock().unwrap() = NotifyScheduleMode::ReturnObservationUnavailable;
    let mut worker = HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>()
        .on_error(|_| panic!("observer unwound"))
        .build()
        .unwrap();
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || worker.step()));
    assert_eq!(
        unwind.unwrap_err().downcast_ref::<&str>(),
        Some(&"observer unwound")
    );
    *hooks.notify_schedule.lock().unwrap() = NotifyScheduleMode::Noop;
    assert!(HomeWorkerBuilder::new(&home)
        .on_schedule::<Notify>()
        .build()
        .is_ok());
}

#[test]
fn worker_observations_match_the_boundary_vector() {
    use crate::suite::tier_one_producers::builder;
    const MODEL: &str =
        include_str!("../../../../../../proofs/lean/HostSoundness/OpenAndOpsBoundary.lean");
    let missing = builder().open();
    assert!(
        matches!(&missing, Err(e) if e.code() == "HOST_PRODUCER_UNREGISTERED"),
        "expected HOST_PRODUCER_UNREGISTERED, got {:?}",
        missing.as_ref().err()
    );
    let (home, session) = opened(&clock());
    let mut observed = vec![u64::from(missing.is_ok()), u64::from(home.clock().is_ok())];
    let first = register(&home);
    observed.push(u64::from(first.is_ok()));
    observed.push(u64::from(register(&home).is_ok()));
    drop(first);
    let id = notify(&session, 71);
    let (sent, received) = mpsc::channel();
    let ledger = home.clone();
    let worker = HomeWorkerBuilder::new(&home)
        .on_schedule::<File>()
        .on_effect::<Notice>(move |send, notice| {
            let entry = OpsHome::new(&ledger).effect(send.pin().effect())?;
            sent.send((notice.ticket, entry.state())).unwrap();
            Ok(DriverOutcome::Completed)
        })
        .build();
    observed.push(u64::from(worker.is_ok()));
    let mut worker = worker.unwrap();
    assert_eq!(
        OpsHome::new(&home).effect(id).unwrap().state(),
        EffectState::Pending
    );
    observed.push(u64::from(received.try_recv().is_ok()));
    worker.drain_due().unwrap();
    let (ticket, state) = received.try_recv().unwrap();
    assert_eq!(ticket, 71);
    observed.push(u64::from(matches!(state, EffectState::InFlight { .. })));
    assert_eq!(
        OpsHome::new(&home).effect(id).unwrap().state(),
        EffectState::Completed
    );
    worker.wake();
    worker.drain_due().unwrap();
    observed.push(u64::from(received.try_recv().is_ok()));
    assert_eq!(observed, numbers(definition(MODEL, "observations")));
}
