//! Forward progress across destination windows and cancelled operation owners.
use super::*;
use worth_home::{EffectPin, ForkNote};
use worth_relational::DurabilityPolicy;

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

// Only MAIN can own an operation. A Home-only duplicate survives
// undo of the domain commit, independently of its history.
pub(super) fn duplicate(home: &Home) -> u64 {
    let receipt = home
        .act(MAIN, |tx| {
            tx.enqueue_effect(intent(1));
            Ok(())
        })
        .unwrap()
        .1;
    assert!(receipt.commit().is_none());
    receipt.effects()[0]
}

fn delete_preview(home: &Home, owner: u64) {
    let before = home.effect(owner).unwrap();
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
    home.delete_branch(branch, None, worth_home::DeleteNote::None)
        .unwrap();
    assert_eq!(home.effect(held).unwrap().state(), State::Cancelled);
    assert_eq!(home.effect(owner).unwrap(), before);
}

fn withdrawn_owner(seen: bool, delete: bool) {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &time);
    let first = enqueue(&home, 1);
    let second = duplicate(&home);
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
        delete_preview(&home, first);
        assert!(!home.effect(second).unwrap().is_dispatchable());
    }
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    assert_eq!(home.effect(first).unwrap().state(), State::Cancelled);
    let closed = home.effect(first).unwrap();
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(), &time);
    home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap();
    assert_eq!(home.next_due().unwrap(), Some(deadline));
    advance_to(&time, &home, deadline);
    assert_eq!(custody::dispatch(&home, Sent::Completed).effect(), second);
    let successor = home.effect(second).unwrap();
    assert_eq!(
        (successor.generation(), successor.sends()),
        (closed.generation() + 1, 1)
    );
    home.expected_head(MAIN)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    assert_eq!(
        home.drive_effects(&Adapter(no_send, no_probe), 2).unwrap(),
        Default::default()
    );
    assert_eq!(home.next_due().unwrap(), None);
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
fn deleting_a_preview_keeps_the_waiter_blocked_until_the_owner_withdraws() {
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
    let owner = enqueue(&home, 1);
    let duplicate = waiting.then(|| duplicate(&home));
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
        delete_preview(&home, owner);
    } else {
        home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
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
fn deleting_a_preview_keeps_an_exhausted_operation_parked() {
    exhausted_owner(true, true);
}

#[test]
fn withdrawal_before_first_release_preserves_the_fence_for_the_next_waiter() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &time);
    let first = enqueue(&home, 1);
    let second = add(&home, "intermediate", [3], 1);
    let third = duplicate(&home);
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
    // Withdraw the intermediate waiter before the owner, in MAIN history order.
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    assert_eq!(home.effect(second).unwrap().state(), State::Cancelled);
    assert_eq!(home.effect(second).unwrap().generation(), 0);
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    assert_eq!(home.effect(third).unwrap().next_due(), Some(deadline));
    drop(home);
    let home = open(&disk, schema(), &time);
    advance_to(&time, &home, deadline);
    assert_eq!(custody::dispatch(&home, Sent::Accepted).effect(), third);
    assert_eq!(home.effect(third).unwrap().generation(), 2);
    home.expected_head(MAIN)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    home.expected_head(MAIN)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    home.drive_effects(&Adapter(no_send, no_probe), 2).unwrap();
    assert_eq!(
        home.next_due().unwrap(),
        home.effect(third).unwrap().next_due()
    );
}

/// Sends the owner once with a duplicate waiting, has the provider close
/// that send, and withdraws the owner.
pub(super) fn undo_after_closure(home: &Home, time: &ManualClock) -> EffectPin {
    let pin = custody::dispatch(home, Sent::Uncertain);
    home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap();
    advance(time, home);
    home.drive_effects(
        &Adapter(no_send, |_: &Probe<'_>| Answer::ProvenNotExecuted),
        1,
    )
    .unwrap();
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    pin
}

#[test]
fn confirmation_contradicting_a_transferred_fence_stops_the_successor() {
    let time = clock();
    let home = open(&RamDisk::new(), schema(), &time);
    enqueue(&home, 1);
    let next = duplicate(&home);
    let pin = undo_after_closure(&home, &time);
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
fn preview_deletion_cancels_unbound_work_without_withdrawing_the_live_successor() {
    let time = clock();
    let home = open(&RamDisk::new(), schema(), &time);
    let first = enqueue(&home, 1);
    let second = duplicate(&home);
    let b = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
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
    advance(&time, &home);
    home.drive_effects(
        &Adapter(no_send, |_: &Probe<'_>| Answer::ProvenNotExecuted),
        1,
    )
    .unwrap();
    let deadline = home.effect(first).unwrap().next_due().unwrap();
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    let successor = home.effect(second).unwrap();
    assert_eq!(successor.next_due(), Some(deadline));
    assert_eq!(successor.generation(), 0);
    home.delete_branch(b, None, worth_home::DeleteNote::None)
        .unwrap();
    let inactive = home.effect(unbound).unwrap();
    assert_eq!(inactive.state(), State::Cancelled);
    assert!(!inactive.is_dispatchable());
    assert_eq!(home.effect(second).unwrap(), successor);
    advance(&time, &home);
    assert_eq!(custody::dispatch(&home, Sent::Completed).effect(), second);
    assert_eq!(home.effect(second).unwrap().generation(), 2);
}
