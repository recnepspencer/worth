//! Duplicate enqueues, disappearing origins and delayed provider replies.
use super::*;
use worth_home::EffectPin;
use worth_home::ForkNote;
use worth_relational::{DurabilityPolicy, Error};

pub(super) fn dispatch(home: &Home, answer: Sent) -> EffectPin {
    let saved = Mutex::new(None);
    let driver = Adapter(
        |send: &Dispatch<'_>| {
            *saved.lock().unwrap() = Some(send.pin());
            answer
        },
        no_probe,
    );
    assert_eq!(home.drive_effects(&driver, 1).unwrap().dispatched, 1);
    saved.into_inner().unwrap().unwrap()
}

#[test]
fn one_provider_key_has_one_owner_across_rows_reopen_and_closure() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    let owner = enqueue(&home, 1);
    let repeat = |home: &Home, name: &str| {
        home.act(MAIN, |tx| {
            label(tx, name, 1);
            tx.enqueue_effect(intent(1));
            Ok(())
        })
        .unwrap()
        .1
        .effects()[0]
    };
    let duplicate = repeat(&home, "duplicate");
    let provider = provider(Sent::Uncertain);
    let report = home.drive_effects(&provider, 2).unwrap();
    assert_eq!((report.dispatched, report.uncertain), (1, 1));
    assert_eq!(provider.sent.lock().unwrap().len(), 1);
    assert_eq!(home.effect(duplicate).unwrap().generation(), 0);
    assert!(!home.effect(duplicate).unwrap().is_dispatchable());
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(), &clock);
    repeat(&home, "after checkpoint");
    assert_eq!(
        home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap(),
        Default::default()
    );
    advance(&clock, &home);
    let closed = Adapter(no_send, |_: &Probe<'_>| Answer::ProvenNotExecuted);
    assert_eq!(home.drive_effects(&closed, 2).unwrap().reconciled, 1);
    assert!(home.due_effects(1).unwrap().is_empty());
    advance(&clock, &home);
    assert_eq!(dispatch(&home, Sent::Completed).effect(), owner);
    assert_eq!(home.effect(owner).unwrap().generation(), 2);
    repeat(&home, "after completion");
    let distinct = enqueue(&home, 2);
    assert_eq!(home.drive_effects(&provider, 2).unwrap().dispatched, 1);
    assert_eq!(home.effect(distinct).unwrap().generation(), 1);
}

#[test]
fn a_second_worker_cannot_release_an_identical_operation_during_dispatch() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let ids = home
        .act(MAIN, |tx| {
            label(tx, "same batch", 1);
            tx.enqueue_effect(intent(1));
            tx.enqueue_effect(intent(1));
            Ok(())
        })
        .unwrap()
        .1;
    let driver = Adapter(
        |_: &Dispatch<'_>| {
            assert_eq!(
                home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap(),
                Default::default()
            );
            Sent::Accepted
        },
        no_probe,
    );
    home.drive_effects(&driver, 1).unwrap();
    assert_eq!(
        home.effect(ids.effects()[0]).unwrap().state(),
        State::Accepted
    );
    assert_eq!(home.effect(ids.effects()[1]).unwrap().generation(), 0);
}

#[test]
fn preview_deletion_preserves_live_questions_dead_letters_and_authenticated_completion() {
    for answer in [Sent::Accepted, Sent::Uncertain] {
        let (disk, clock) = (RamDisk::new(), clock());
        let sec = Duration::from_secs(1);
        let retry = EffectRetry::new(sec, sec, 2, 1, sec, sec).unwrap();
        let home = Home::open(
            RamMedia::new(&disk),
            schema(),
            config(&clock).effect_retry(retry),
        )
        .unwrap()
        .0;
        let owner = enqueue(&home, 1);
        let branch = home
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        let held = home
            .act(branch, |tx| {
                tx.enqueue_effect(intent(1));
                Ok(())
            })
            .unwrap()
            .1
            .effects()[0];
        let pin = dispatch(&home, answer);
        assert_eq!(pin.effect(), owner);
        home.delete_branch(branch, None, worth_home::DeleteNote::None)
            .unwrap();
        assert_eq!(home.effect(held).unwrap().state(), State::Cancelled);
        let held = Adapter(no_send, |_: &Probe<'_>| Answer::StillUncertain);
        advance(&clock, &home);
        assert_eq!(home.drive_effects(&held, 1).unwrap().reconciled, 1);
        assert_eq!(home.dead_letters(None, 1).unwrap()[0].id(), pin.effect());
        home.checkpoint().unwrap();
        drop(home);
        let home = open(&disk, schema(), &clock);
        home.resume_probe(pin.effect(), 1).unwrap();
        assert_eq!(home.drive_effects(&held, 1).unwrap().reconciled, 1);
        assert_eq!(home.effect(pin.effect()).unwrap().state(), State::Uncertain);
        assert!(matches!(
            home.report(pin, Answer::Confirmed).unwrap(),
            Inbound::Recorded(_)
        ));
        assert_eq!(home.effect(pin.effect()).unwrap().state(), State::Completed);
        assert!(home.dead_letters(None, 1).unwrap().is_empty());
    }
}

#[test]
fn expired_worker_return_retires_ownership_without_settling_a_terminal_fact() {
    for (elapsed, reply) in [(30, Sent::Uncertain), (31, Sent::Completed)] {
        let (disk, clock) = (RamDisk::new(), clock());
        let home = open(&disk, schema(), &clock);
        let id = enqueue(&home, 1);
        let driver = Adapter(
            |_: &Dispatch<'_>| {
                clock.advance(Duration::from_secs(elapsed)).unwrap();
                reply
            },
            no_probe,
        );
        home.drive_effects(&driver, 1).unwrap();
        assert_eq!(home.effect(id).unwrap().state(), State::Uncertain);
        assert_eq!(home.census().unwrap().in_flight_effects, 0);
        home.close().unwrap();
        drop(home);
        let home = open(&disk, schema(), &clock);
        let question = Adapter(no_send, |_: &Probe<'_>| Answer::Confirmed);
        assert_eq!(home.drive_effects(&question, 1).unwrap().reconciled, 1);
        assert_eq!(home.effect(id).unwrap().state(), State::Completed);
    }
}

#[test]
fn close_during_renewal_sync_drains_the_same_claim_as_uncertain() {
    let (disk, clock) = (RamDisk::new(), clock());
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&disk, Gated::WalSync, &gate);
    let home = Home::open_shared(media, schema(), config(&clock))
        .unwrap()
        .0;
    let id = enqueue(&home, 1);
    let (drive, stalled, time) = (home.clone(), gate.clone(), clock.clone());
    let worker = spawn(move || {
        drive.drive_effects(
            &Adapter(
                |send: &Dispatch<'_>| {
                    time.advance(Duration::from_secs(1)).unwrap();
                    stalled.arm();
                    assert!(send.renew().is_err());
                    Sent::Uncertain
                },
                no_probe,
            ),
            1,
        )
    });
    gate.await_parked();
    let result = home.close();
    gate.release();
    assert!(matches!(result, Err(Error::HoldersRemain(_))));
    worker.finish("release during close").unwrap();
    home.close().unwrap();
    drop(home);
    let home = open(&disk, schema(), &clock);
    let held = home.effect(id).unwrap();
    assert_eq!((held.state(), held.generation()), (State::Uncertain, 1));
    advance(&clock, &home);
    assert_eq!(
        home.drive_effects(&Adapter(no_send, |_: &Probe<'_>| Answer::Confirmed), 1)
            .unwrap()
            .reconciled,
        1
    );
}

#[test]
fn undo_and_redo_preserve_the_exhausted_send_dead_letter() {
    let clock = clock();
    let sec = Duration::from_secs(1);
    let retry = EffectRetry::new(sec, sec, 1, 2, sec, sec).unwrap();
    let home = Home::open(
        RamMedia::new(&RamDisk::new()),
        schema(),
        config(&clock).effect_retry(retry),
    )
    .unwrap()
    .0;
    let id = enqueue(&home, 1);
    dispatch(&home, Sent::Uncertain);
    advance(&clock, &home);
    home.drive_effects(
        &Adapter(no_send, |_: &Probe<'_>| Answer::ProvenNotExecuted),
        1,
    )
    .unwrap();
    assert_eq!(home.dead_letters(None, 1).unwrap()[0].id(), id);
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    assert_eq!(home.effect(id).unwrap().state(), State::Cancelled);
    assert_eq!(
        home.dead_letters(None, 2).unwrap(),
        [home.effect(id).unwrap()]
    );
    home.expected_head(MAIN)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    assert_eq!(
        home.dead_letters(None, 1).unwrap()[0].disposition(),
        Status::SendsExhausted
    );
    assert_eq!(home.next_due().unwrap(), None);
}

#[test]
fn a_negative_replayed_after_a_completed_retry_cannot_quarantine_it() {
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    let id = enqueue(&home, 1);
    dispatch(&home, Sent::Uncertain);
    advance(&clock, &home);
    let evidence = Mutex::new(None);
    let resolve = Adapter(no_send, |question: &Probe<'_>| {
        *evidence.lock().unwrap() = Some(question.pin());
        Answer::ProvenNotExecuted
    });
    home.drive_effects(&resolve, 1).unwrap();
    advance(&clock, &home);
    dispatch(&home, Sent::Completed);
    let clean = home.effect(id).unwrap();
    assert_eq!((clean.state(), clean.generation()), (State::Completed, 2));
    let old = evidence.into_inner().unwrap().unwrap();
    assert_eq!(
        home.report(old, Answer::ProvenNotExecuted).unwrap(),
        Inbound::AlreadyRecorded
    );
    assert_eq!(home.effect(id).unwrap(), clean);
    assert!(home.dead_letters(None, 1).unwrap().is_empty());
}

#[test]
fn opening_a_gesture_does_not_retire_its_durable_parents_held_work() {
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    let id = enqueue(&home, 1);
    dispatch(&home, Sent::Accepted);
    home.begin_gesture(MAIN, None).unwrap();
    advance(&clock, &home);
    home.drive_effects(&Adapter(no_send, |_: &Probe<'_>| Answer::Confirmed), 1)
        .unwrap();
    assert_eq!(home.effect(id).unwrap().state(), State::Completed);
}
