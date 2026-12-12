//! Policy changes, owner intervention and competition for a single turn.
use super::*;

#[test]
fn retry_bounds_require_positive_exact_microseconds_and_ordered_intervals() {
    let tick = Duration::from_micros(1);
    let two = tick * 2;
    for bad in [Duration::ZERO, Duration::from_nanos(1500), Duration::MAX] {
        assert!(EffectRetry::new(bad, bad, 1, 1, tick, tick).is_err());
        assert!(EffectRetry::new(tick, tick, 1, 1, bad, bad).is_err());
    }
    assert!(EffectRetry::new(two, tick, 1, 1, tick, tick).is_err());
    assert!(EffectRetry::new(tick, tick, 1, 1, two, tick).is_err());
    assert!(EffectRetry::new(tick, tick, 0, 1, tick, tick).is_err());
    assert!(EffectRetry::new(tick, tick, 1, 0, tick, tick).is_err());
    assert!(EffectRetry::new(tick, tick, u32::MAX, u32::MAX, tick, tick).is_ok());
}

#[test]
fn only_new_enqueues_take_the_edited_budget_and_exhaustion_cannot_resume_sends() {
    let (disk, clock) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &clock);
    let first = enqueue(&home, 1);
    let sec = Duration::from_secs(1);
    drop(home);
    let policy = EffectRetry::new(sec, sec, 1, 2, 2 * sec, 3 * sec).unwrap();
    let home = Home::open(
        RamMedia::new(&disk),
        schema(),
        config(&clock).effect_retry(policy),
    )
    .unwrap()
    .0;
    let second = enqueue(&home, 2);
    assert_ne!(
        home.effect(first).unwrap().policy_revision(),
        home.effect(second).unwrap().policy_revision()
    );
    let provider = Adapter(
        |s: &Dispatch<'_>| {
            if s.key().operation == 2 {
                let start = home.clock().unwrap().unix_micros();
                clock.advance(sec + sec / 2).unwrap();
                assert_eq!(s.renew().unwrap().unix_micros(), start + 3_000_000);
                clock.advance(sec).unwrap();
                assert!(s.renew().is_err());
            }
            Sent::Uncertain
        },
        |_: &Probe<'_>| Answer::ProvenNotExecuted,
    );
    home.drive_effects(&provider, 2).unwrap();
    clock.advance(sec).unwrap();
    let result = home.drive_effects(&provider, 2).unwrap();
    assert_eq!(result.reconciled, 2);
    let dead = home.dead_letters(None, 2).unwrap();
    assert_eq!(dead.len(), 1);
    assert_eq!(
        (dead[0].id(), dead[0].disposition()),
        (second, Status::SendsExhausted)
    );
    assert!(home.resume_probe(second, 1).is_err());
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(), &clock);
    clock.advance(sec).unwrap();
    assert_eq!(
        home.drive_effects(&super::provider(Sent::Completed), 8)
            .unwrap()
            .dispatched,
        1
    );
    assert_eq!(home.effect(first).unwrap().generation(), 2);
    assert_eq!(home.effect(second).unwrap().generation(), 1);
    let third = enqueue(&home, 3);
    assert_eq!(
        home.effect(third).unwrap().policy_revision(),
        dead[0].policy_revision()
    );
}

#[test]
fn an_expired_probe_can_only_be_replaced_by_a_question_and_its_late_negative_is_stale() {
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    let id = enqueue(&home, 1);
    home.drive_effects(&provider(Sent::Accepted), 1).unwrap();
    advance(&clock, &home);
    let gate = Arc::new(Gate::default());
    gate.arm();
    let parked = gate.clone();
    let worker = home.clone();
    let slow = spawn(move || {
        worker.drive_effects(
            &Adapter(no_send, |_: &Probe<'_>| {
                parked.pass();
                Answer::ProvenNotExecuted
            }),
            1,
        )
    });
    gate.await_parked();
    let observer = Adapter(no_send, |_: &Probe<'_>| Answer::StillUncertain);
    let before = home.drive_effects(&observer, 1);
    clock.advance(Duration::from_secs(30)).unwrap();
    let after = home.drive_effects(&observer, 1);
    gate.release();
    slow.finish("slow probe").unwrap();
    assert_eq!(before.unwrap(), Default::default());
    assert_eq!(after.unwrap().reconciled, 1);
    let row = home.effect(id).unwrap();
    assert_eq!(
        (row.probes(), row.state(), row.generation()),
        (2, State::Uncertain, 1)
    );
}

#[test]
fn disabled_destinations_do_not_consume_the_enabled_bound() {
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    home.set_effect_posture(EffectPosture::Inert).unwrap();
    home.act(MAIN, |tx| {
        label(tx, "destinations", 1);
        for destination in 1..=300 {
            tx.enqueue_effect(EffectIntent {
                destination,
                ..intent(destination)
            });
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(home.next_due().unwrap(), None);
    // The audit destination must not expose the global wake projection.
    home.set_effect_posture(EffectPosture::Scoped([u64::MAX].into()))
        .unwrap();
    assert_eq!(home.next_due().unwrap(), None);
    assert!(home.due_effects(1).unwrap().is_empty());
    home.set_effect_posture(EffectPosture::Live).unwrap();
    assert!(home.next_due().unwrap().is_some());
    assert!(home
        .set_effect_posture(EffectPosture::Scoped((1..=257).collect()))
        .is_err());
    home.set_effect_posture(EffectPosture::Scoped([1, 300].into()))
        .unwrap();
    let driver = provider(Sent::Completed);
    assert_eq!(home.drive_effects(&driver, 8).unwrap().dispatched, 2);
    assert_eq!(
        driver
            .sent
            .lock()
            .unwrap()
            .iter()
            .map(|key| key.destination)
            .collect::<Vec<_>>(),
        [1, 300]
    );
    assert_eq!(home.next_due().unwrap(), None);
    home.census().unwrap();
}

#[test]
fn single_turns_rotate_past_a_send_backlog_to_due_questions_and_other_destinations() {
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    let id = enqueue(&home, 1);
    home.drive_effects(&provider(Sent::Uncertain), 1).unwrap();
    advance(&clock, &home);
    home.act(MAIN, |tx| {
        label(tx, "backlog", 1);
        for i in 2..=20 {
            tx.enqueue_effect(intent(i));
        }
        tx.enqueue_effect(EffectIntent {
            destination: 4,
            ..intent(21)
        });
        Ok(())
    })
    .unwrap();
    let driver = provider(Sent::Completed);
    assert_eq!(home.drive_effects(&driver, 1).unwrap().reconciled, 1);
    assert_eq!(home.effect(id).unwrap().state(), State::Completed);
    for _ in 0..2 {
        assert_eq!(home.drive_effects(&driver, 1).unwrap().dispatched, 1);
    }
    assert_eq!(
        driver
            .sent
            .lock()
            .unwrap()
            .iter()
            .map(|key| key.operation)
            .collect::<Vec<_>>(),
        [21, 2]
    );
}

#[test]
fn a_full_page_of_sleeping_questions_cannot_hide_an_earlier_send() {
    let clock = clock();
    let home = open(&RamDisk::new(), schema(), &clock);
    home.act(MAIN, |tx| {
        label(tx, "many", 1);
        for destination in 1..=256 {
            tx.enqueue_effect(EffectIntent {
                destination,
                ..intent(destination)
            });
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(
        home.drive_effects(&provider(Sent::Accepted), 256)
            .unwrap()
            .dispatched,
        256
    );
    let future = home.next_due().unwrap().unwrap();
    home.act(MAIN, |tx| {
        label(tx, "ready", 1);
        tx.enqueue_effect(EffectIntent {
            destination: 255,
            ..intent(1000)
        });
        Ok(())
    })
    .unwrap();
    assert!(home.next_due().unwrap().unwrap() < future);
    let driver = provider(Sent::Completed);
    assert_eq!(home.drive_effects(&driver, 1).unwrap().dispatched, 1);
    assert_eq!(driver.sent.lock().unwrap()[0].operation, 1000);
    assert_eq!(home.next_due().unwrap(), Some(future));
}
