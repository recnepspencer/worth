use super::super::fixture::SCOPE;
use super::*;
use worth_query_host::{Ability, EffectPin, Grant, GrantTarget, Inbound, Rights, Timestamp, MAIN};

#[test]
fn delayed_read_and_regressed_clock_cannot_restore_disclosure() {
    let twin = |hidden| {
        let world = World::new();
        let [a, b, _] = &world.nodes;
        let home = a.leader().unwrap();
        let writer = enroll(&home, "author");
        let row = ticket(&a.session(writer).unwrap());
        let g = home.governance();
        let clerk = g.register_principal(b"clerk").unwrap();
        let target = GrantTarget::Scope(SCOPE);
        g.grant(&Grant::allow(
            g.grant_id(b"enter"),
            clerk,
            Rights::of(&[Ability::Enter]),
            GrantTarget::Branch(MAIN),
        ))
        .unwrap();
        g.grant(
            &Grant::allow(
                g.grant_id(b"temporary"),
                clerk,
                Rights::of(&[Ability::Read]),
                target,
            )
            .expiring_at(Timestamp::from_unix_micros(23_000_000)),
        )
        .unwrap();
        let reader = a.session(clerk).unwrap();
        let pin = reader.pin().unwrap();
        assert!(pin.row(row).is_ok());
        if hidden {
            g.register_principal(b"hidden").unwrap();
        }
        world.replay_read.store(true, Ordering::Release);
        assert!(pin.row(row).is_err());
        world.replay_read.store(false, Ordering::Release);
        world.clocks[0].advance(Duration::from_secs(15)).unwrap();
        assert!(reader.can(Ability::Read, target).unwrap());
        assert!(a.status().unwrap().store.authority_floor >= 26_000_000);
        a.synchronize().unwrap();
        world.offline.store(true, Ordering::Release);
        world.elect(1);
        assert!(pin.row(row).is_err());
        let fresh = b.session(clerk).unwrap();
        assert!(!fresh.can(Ability::Read, target).unwrap());
        let leader = b.leader().unwrap();
        let next = leader.governance();
        let grant = next.grant_id(b"restored");
        next.grant(&Grant::allow(
            grant,
            clerk,
            Rights::of(&[Ability::Read]),
            target,
        ))
        .unwrap();
        let held = fresh.pin().unwrap();
        assert!(held.row(row).is_ok());
        next.revoke(target, grant).unwrap();
        held.row(row).err().unwrap().spec().code
    };
    assert_eq!(twin(false), twin(true));
}

struct Paused<'a> {
    provider: &'a Provider,
    world: &'a World,
    accept_first: bool,
    pin: Mutex<Option<EffectPin>>,
}
impl FencedProvider for Paused<'_> {
    fn register(&self, f: &ProviderFence) -> bool {
        self.provider.register(f)
    }
}
impl EffectDriver for Paused<'_> {
    fn dispatch(&self, send: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        let term = send.attempt().incarnation().unwrap();
        *self.pin.lock().unwrap() = Some(send.pin());
        if self.accept_first {
            assert!(self.provider.accept(term, *send.key()));
        }
        // Re-enter while the call is outstanding. The new voter must
        // recover the committed claim, even without a settlement.
        self.world.nodes[0].synchronize().unwrap();
        self.world.offline.store(true, Ordering::Release);
        self.world.elect(1);
        let b = &self.world.nodes[1];
        assert_eq!(b.drive_effects(7, self.provider, 1).unwrap().reconciled, 1);
        assert!(!self.provider.accept(term, *send.key()));
        DriverOutcome::Completed
    }
    fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
        panic!("fresh claim expected")
    }
}
#[test]
fn fenced_dispatch_resuming_after_election_cannot_send_or_settle() {
    for accept_first in [true, false] {
        let world = World::new();
        let [a, b, _] = &world.nodes;
        let actor = enroll(&a.leader().unwrap(), "operator");
        let session = a.session(actor).unwrap();
        let row = ticket(&session);
        notify(&session, row.id(), 1).unwrap().executed().unwrap();
        let provider = Provider::default();
        provider.registered.store(true, Ordering::Release);
        let paused = Paused {
            provider: &provider,
            world: &world,
            accept_first,
            pin: Mutex::default(),
        };
        assert!(a.drive_effects(7, &paused, 1).is_err());
        assert_eq!(
            provider.accepted.lock().unwrap().len(),
            usize::from(accept_first)
        );
        let pin = paused.pin.lock().unwrap().unwrap();
        let home = b.leader().unwrap();
        let ledger = home.effects();
        assert!(ledger
            .report(pin, ReconcileOutcome::ProvenNotExecuted)
            .is_err());
        if accept_first {
            assert!(matches!(
                ledger.report(pin, ReconcileOutcome::Confirmed),
                Ok(Inbound::Recorded(_))
            ));
            assert!(matches!(
                ledger.report(pin, ReconcileOutcome::Confirmed),
                Ok(Inbound::AlreadyRecorded)
            ));
            assert!(matches!(
                ledger.report(pin, ReconcileOutcome::ProvenNotExecuted),
                Ok(Inbound::ConflictingReport {
                    recorded: EffectState::Completed
                })
            ));
        }
    }
}
#[test]
fn drain_hands_off_without_reopening_a_retired_window() {
    let world = World::new();
    let [a, b, _] = &world.nodes;
    let home = a.leader().unwrap();
    let actor = enroll(&home, "operator");
    let session = a.session(actor).unwrap();
    let subject = ticket(&session).id();
    let key = RunKey::windowed(home.clock().unwrap(), [4; 32]);
    let submit = |s: &Session<Ops>| {
        s.act::<Notify, _>(
            Run::Keyed {
                key,
                request: [5; 32],
            },
            subject,
            None,
            |w| w.send_effect(intent(1)),
        )
    };
    submit(&session).unwrap().executed().unwrap();
    world.clocks[0].advance(Duration::from_secs(60)).unwrap();
    assert_eq!(
        home.storage()
            .retire_keyed_runs(Duration::from_secs(30))
            .unwrap(),
        1
    );
    a.synchronize().unwrap();
    assert_eq!(a.drain().unwrap(), worth_query_host::DrainStatus::Drained);
    assert!(session.pin().is_err());
    assert!(matches!(
        submit(&b.session(actor).unwrap()),
        Err(Error::IdempotencyUnknown { .. })
    ));
}
