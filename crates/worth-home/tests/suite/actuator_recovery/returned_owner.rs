//! A withdrawn owner that a redo brought back no longer sends, but its
//! provider may still confirm the send it made before the key passed on.
use super::{
    handoff::{duplicate, undo_after_closure},
    *,
};
use worth_home::EffectPin;
use worth_relational::Error;

/// The first owner sent once and was closed, withdrawn and redone. Its
/// duplicate owns the key and has answered `reply` to its own send.
struct Returned {
    home: Home,
    disk: RamDisk,
    time: Arc<ManualClock>,
    first: u64,
    next: u64,
    sent: EffectPin,
}

fn returned(reply: Sent) -> Returned {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &time);
    let first = enqueue(&home, 1);
    let next = duplicate(&home);
    let sent = undo_after_closure(&home, &time);
    advance(&time, &home);
    assert_eq!(custody::dispatch(&home, reply).effect(), next);
    home.expected_head(MAIN)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap();
    let row = home.effect(first).unwrap();
    assert_eq!((row.state(), row.generation()), (State::Pending, 1));
    assert!(!row.is_dispatchable());
    Returned {
        home,
        disk,
        time,
        first,
        next,
        sent,
    }
}

impl Returned {
    /// The confirmation of the first send parks the operation for good.
    fn parks_both_rows(self, pin: EffectPin, recorded: State) {
        let report = self.home.report(pin, Answer::Confirmed).unwrap();
        assert_eq!(
            report,
            Inbound::ConflictingReport { recorded },
            "the first send ran although the provider had closed it"
        );
        drop(self.home);
        let home = open(&self.disk, schema(), &self.time);
        for row in [self.first, self.next] {
            assert_eq!(
                home.effect(row).unwrap().disposition(),
                Status::Contradictory
            );
        }
        assert_eq!(home.next_due().unwrap(), None);
        self.time.advance(Duration::from_secs(3600)).unwrap();
        home.drive_effects(&Adapter(no_send, no_probe), 2).unwrap();
    }
}

#[test]
fn a_waiting_former_owner_still_stops_its_successor() {
    let at = returned(Sent::Uncertain);
    let pin = at.sent;
    at.parks_both_rows(pin, State::Pending);
}

#[test]
fn a_callback_that_looks_up_a_waiting_former_owner_stops_its_successor() {
    let at = returned(Sent::Uncertain);
    let key = intent(1).key(at.home.home_id());
    let pin = at.home.effect_pin(at.first, &key).unwrap();
    at.parks_both_rows(pin, State::Pending);
}

#[test]
fn a_former_owner_held_by_a_finished_successor_still_records_the_contradiction() {
    let at = returned(Sent::Completed);
    let pin = at.sent;
    at.parks_both_rows(pin, State::Pending);
}

#[test]
fn a_held_former_owner_withdrawn_again_still_records_the_contradiction() {
    let at = returned(Sent::Completed);
    at.home
        .undo(&at.home.expected_head(MAIN).unwrap(), None)
        .unwrap();
    let pin = at.sent;
    at.parks_both_rows(pin, State::Cancelled);
}

/// A duplicate that only waited has no send of its own to confirm.
#[test]
fn a_waiter_that_never_sent_has_nothing_to_confirm() {
    let time = clock();
    let home = open(&RamDisk::new(), schema(), &time);
    enqueue(&home, 1);
    let waiter = duplicate(&home);
    let key = intent(1).key(home.home_id());
    let early = home.effect_pin(waiter, &key).unwrap();
    custody::dispatch(&home, Sent::Uncertain);
    home.drive_effects(&Adapter(no_send, no_probe), 1).unwrap();
    assert!(matches!(
        home.effect_pin(waiter, &key),
        Err(Error::EffectDispatchHeld { effect }) if effect == waiter
    ));
    let before = home.effect(waiter).unwrap();
    assert!(before.waiting_on().is_some());
    assert_eq!(
        home.report(early, Answer::Confirmed).unwrap(),
        Inbound::RetryBeforeAcceptance
    );
    assert_eq!(home.effect(waiter).unwrap(), before);
}
