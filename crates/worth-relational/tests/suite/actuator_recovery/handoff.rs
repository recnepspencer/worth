//! Forward progress across destination windows and cancelled operation owners.
use super::*;
use worth_relational::{no_note, DurabilityPolicy, Error};

fn add(
    home: &Home,
    name: &str,
    destinations: impl IntoIterator<Item = u64>,
    operation: u64,
) -> u64 {
    home.act(MAIN, |tx| {
        label(tx, name, 1);
        for destination in destinations {
            tx.enqueue_effect(EffectIntent {
                destination,
                ..intent(operation)
            });
        }
        Ok(())
    })
    .unwrap()
    .1
    .effects()[0]
}

#[test]
fn hot_fresh_sends_cannot_starve_a_ready_retry_beyond_the_sleeping_page() {
    let time = clock();
    let home = open(&RamDisk::new(), schema(), &time);
    let retry = add(&home, "retry", [300], 1);
    custody::dispatch(&home, Sent::Uncertain);
    advance(&time, &home);
    home.drive_effects(
        &Adapter(no_send, |_: &Probe<'_>| Answer::ProvenNotExecuted),
        1,
    )
    .unwrap();
    advance(&time, &home);
    home.set_effect_posture(EffectPosture::Scoped((3..=256).collect()))
        .unwrap();
    add(&home, "sleeping", 3..=256, 1);
    assert_eq!(
        home.drive_effects(&provider(Sent::Accepted), 254)
            .unwrap()
            .dispatched,
        254
    );
    assert!(home.next_due().unwrap().unwrap() > home.clock().unwrap());
    home.set_effect_posture(EffectPosture::Scoped([1, 2].into()))
        .unwrap();
    add(&home, "seed", [1, 2], 1);
    let sends = provider(Sent::Completed);
    home.drive_effects(&sends, 1).unwrap();
    home.set_effect_posture(EffectPosture::Live).unwrap();
    for step in 2..=5 {
        add(&home, &format!("hot {step}"), [1, 2], step);
        assert_eq!(home.drive_effects(&sends, 1).unwrap().dispatched, 1);
        if home.effect(retry).unwrap().state() == State::Completed {
            assert_eq!(home.effect(retry).unwrap().generation(), 2);
            return;
        }
    }
    panic!(
        "the cursor cycled through {:?}",
        sends
            .sent
            .lock()
            .unwrap()
            .iter()
            .map(|key| key.destination)
            .collect::<Vec<_>>()
    );
}

fn original(home: &Home, name: &str) -> (worth_id::BranchId, u64) {
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let first = home
        .act(branch, |tx| {
            label(tx, name, 1);
            tx.enqueue_effect(intent(1));
            Ok(())
        })
        .unwrap()
        .1
        .effects()[0];
    (branch, first)
}

fn withdrawn_owner(seen: bool, delete: bool) {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &time);
    let (branch, first) = original(&home, "original");
    let second = enqueue(&home, 1);
    assert_eq!(custody::dispatch(&home, Sent::Uncertain).effect(), first);
    if seen {
        assert_eq!(
            home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap(),
            Default::default()
        );
        assert!(home.due_effects(1).unwrap().is_empty());
    }
    time.advance(Duration::from_secs(1)).unwrap();
    let close = Adapter(no_send, |_: &Probe<'_>| Answer::ProvenNotExecuted);
    assert_eq!(home.drive_effects(&close, 1).unwrap().reconciled, 1);
    assert_eq!(home.effect(first).unwrap().state(), State::Pending);
    let deadline = home.effect(first).unwrap().next_due().unwrap();
    if delete {
        home.delete_branch(branch, None, |_| Ok::<_, Error>(()))
            .unwrap();
        advance(&time, &home);
        home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap();
    } else {
        home.undo(branch, None).unwrap();
    }
    assert_eq!(home.effect(first).unwrap().state(), State::Cancelled);
    let closed = home.effect(first).unwrap();
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(), &time);
    if !delete {
        home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap();
        assert_eq!(home.next_due().unwrap(), Some(deadline));
        advance_to(&time, &home, deadline);
    }
    assert_eq!(custody::dispatch(&home, Sent::Completed).effect(), second);
    let successor = home.effect(second).unwrap();
    assert_eq!(
        (successor.generation(), successor.sends()),
        (closed.generation() + 1, 1)
    );
    if !delete {
        home.redo(branch, None).unwrap();
        assert_eq!(
            home.drive_effects(&Adapter(no_send, no_probe), 2).unwrap(),
            Default::default()
        );
        assert_eq!(home.next_due().unwrap(), None);
    }
}

#[test]
fn undo_releases_a_proven_unsent_owner_before_the_duplicate_is_seen() {
    withdrawn_owner(false, false);
}

#[test]
fn undo_wakes_a_duplicate_that_already_waited_and_redo_cannot_resend() {
    withdrawn_owner(true, false);
}

#[test]
fn deleting_a_proven_unsent_owner_wakes_its_waiter() {
    withdrawn_owner(true, true);
}

fn exhausted_owner(waiting: bool, delete: bool) {
    let (disk, time) = (RamDisk::new(), clock());
    let sec = Duration::from_secs(1);
    let policy = EffectRetry::new(sec, sec, 1, 2, sec, sec).unwrap();
    let home = Home::open(
        RamMedia::new(&disk),
        schema(),
        config(&time).effect_retry(policy),
    )
    .unwrap()
    .0;
    let (branch, owner) = original(&home, "original");
    let duplicate = waiting.then(|| enqueue(&home, 1));
    assert_eq!(custody::dispatch(&home, Sent::Uncertain).effect(), owner);
    if let Some(id) = duplicate {
        home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap();
        assert!(!home.effect(id).unwrap().is_dispatchable());
    }
    advance(&time, &home);
    let close = Adapter(no_send, |_: &Probe<'_>| Answer::ProvenNotExecuted);
    assert_eq!(home.drive_effects(&close, 1).unwrap().reconciled, 1);
    let exhausted = home.effect(owner).unwrap();
    assert_eq!(exhausted.disposition(), Status::SendsExhausted);
    assert_eq!(home.dead_letters(None, 2).unwrap(), [exhausted]);
    if delete {
        home.delete_branch(branch, None, |_| Ok::<_, Error>(()))
            .unwrap();
    } else {
        home.undo(branch, None).unwrap();
    }
    let duplicate = duplicate.unwrap_or_else(|| enqueue(&home, 1));
    time.advance(sec).unwrap();
    assert_eq!(
        home.drive_effects(&provider(Sent::Completed), 2)
            .unwrap()
            .dispatched,
        0
    );
    assert_eq!(home.effect(duplicate).unwrap().generation(), 0);
    assert_eq!(home.next_due().unwrap(), None);
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(), &time);
    let held = home.effect(owner).unwrap();
    assert_eq!(held.disposition(), Status::SendsExhausted);
    assert_eq!(home.dead_letters(None, 2).unwrap(), [held]);
    assert_eq!(home.next_due().unwrap(), None);
}

#[test]
fn undo_cannot_restart_an_exhausted_operation_for_a_waiting_duplicate() {
    exhausted_owner(true, false);
}

#[test]
fn a_new_duplicate_cannot_restart_an_exhausted_operation_after_undo() {
    exhausted_owner(false, false);
}

#[test]
fn deleting_the_origin_keeps_an_exhausted_operation_parked() {
    exhausted_owner(true, true);
}

#[test]
fn withdrawal_before_first_release_preserves_the_fence_for_the_next_waiter() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &time);
    let (a, first) = original(&home, "original");
    let (b, second) = original(&home, "intermediate");
    let third = enqueue(&home, 1);
    assert_eq!(
        home.drive_effects(&provider(Sent::Uncertain), 3)
            .unwrap()
            .dispatched,
        1
    );
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(), &time);
    advance(&time, &home);
    let close = Adapter(no_send, |_: &Probe<'_>| Answer::ProvenNotExecuted);
    assert_eq!(home.drive_effects(&close, 1).unwrap().reconciled, 1);
    let deadline = home.effect(first).unwrap().next_due().unwrap();
    home.undo(a, None).unwrap();
    assert_eq!(home.effect(second).unwrap().next_due(), Some(deadline));
    assert_eq!(home.effect(second).unwrap().generation(), 0);
    home.undo(b, None).unwrap();
    assert_eq!(home.effect(third).unwrap().next_due(), Some(deadline));
    drop(home);
    let home = open(&disk, schema(), &time);
    advance_to(&time, &home, deadline);
    assert_eq!(custody::dispatch(&home, Sent::Accepted).effect(), third);
    assert_eq!(home.effect(third).unwrap().generation(), 2);
    home.redo(a, None).unwrap();
    home.redo(b, None).unwrap();
    home.drive_effects(&Adapter(no_send, no_probe), 2).unwrap();
    assert_eq!(
        home.next_due().unwrap(),
        home.effect(third).unwrap().next_due()
    );
}

#[test]
fn confirmation_contradicting_a_transferred_fence_stops_the_successor() {
    let time = clock();
    let home = open(&RamDisk::new(), schema(), &time);
    let (branch, _) = original(&home, "original");
    let next = enqueue(&home, 1);
    let pin = custody::dispatch(&home, Sent::Uncertain);
    home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap();
    advance(&time, &home);
    home.drive_effects(
        &Adapter(no_send, |_: &Probe<'_>| Answer::ProvenNotExecuted),
        1,
    )
    .unwrap();
    home.undo(branch, None).unwrap();
    advance(&time, &home);
    assert!(matches!(
        home.report(pin, Answer::Confirmed).unwrap(),
        Inbound::ConflictingReport {
            recorded: State::Cancelled
        }
    ));
    assert_eq!(
        home.effect(next).unwrap().disposition(),
        Status::Contradictory
    );
    assert_eq!(home.next_due().unwrap(), None);
    home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap();
}

#[test]
fn deletion_distinguishes_an_unclaimed_successor_from_an_unbound_request() {
    let time = clock();
    let home = open(&RamDisk::new(), schema(), &time);
    let (a, _) = original(&home, "original");
    let (b, second) = original(&home, "successor");
    let unbound = home
        .act(b, |tx| {
            label(tx, "unrelated", 1);
            tx.enqueue_effect(intent(2));
            Ok(())
        })
        .unwrap()
        .1
        .effects()[0];
    assert_eq!(
        home.drive_effects(&provider(Sent::Uncertain), 2)
            .unwrap()
            .dispatched,
        1
    );
    home.delete_branch(b, None, |_| Ok::<_, Error>(())).unwrap();
    home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap();
    let inactive = home.effect(unbound).unwrap();
    assert_eq!(inactive.state(), State::Pending);
    assert!(!inactive.is_dispatchable());
    advance(&time, &home);
    home.drive_effects(
        &Adapter(no_send, |_: &Probe<'_>| Answer::ProvenNotExecuted),
        1,
    )
    .unwrap();
    home.undo(a, None).unwrap();
    advance(&time, &home);
    home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap();
    assert_eq!(home.effect(second).unwrap().state(), State::Cancelled);
    let third = enqueue(&home, 1);
    assert_eq!(custody::dispatch(&home, Sent::Completed).effect(), third);
    assert_eq!(home.effect(third).unwrap().generation(), 2);
}
