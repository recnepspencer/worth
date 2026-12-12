use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Slow {
    Send,
    Renew,
    Probe,
}
struct ProviderDelay<'a>(&'a ManualClock, Slow);
impl ProviderDelay<'_> {
    fn advance(&self) {
        self.0.advance(Duration::from_secs(15)).unwrap();
    }
}
impl FencedProvider for ProviderDelay<'_> {
    fn register(&self, _: &ProviderFence) -> bool {
        true
    }
}
impl EffectDriver for ProviderDelay<'_> {
    fn dispatch(&self, send: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        if self.1 == Slow::Renew {
            self.advance();
            send.renew().unwrap();
        }
        if self.1 != Slow::Probe {
            self.advance();
        }
        DriverOutcome::Accepted
    }
    fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
        if self.1 == Slow::Probe {
            self.advance();
        }
        ReconcileOutcome::Confirmed
    }
}
fn completes(slow: Slow) {
    let world = World::new();
    let a = &world.nodes[0];
    let actor = enroll(&a.leader().unwrap(), "writer");
    let session = a.session(actor).unwrap();
    let subject = ticket(&session).id();
    notify(&session, subject, 1).unwrap().executed().unwrap();
    let provider = ProviderDelay(&world.clocks[0], slow);
    assert_eq!(a.drive_effects(7, &provider, 2).unwrap().dispatched, 1);
    world.clocks[0].advance(Duration::from_secs(3)).unwrap();
    assert_eq!(a.drive_effects(7, &provider, 2).unwrap().reconciled, 1);
    assert!(
        matches!(notify(&session,subject,1).unwrap(),Acted::Replayed{effects,..} if effects[0].state()==EffectState::Completed)
    );
}
#[test]
fn dispatch_can_outlast_clock_reservation() {
    completes(Slow::Send);
}
#[test]
fn lease_renewal_can_outlast_clock_reservation() {
    completes(Slow::Renew);
}
#[test]
fn reconciliation_can_outlast_clock_reservation() {
    completes(Slow::Probe);
}
#[test]
fn action_body_can_outlast_clock_reservation() {
    let world = World::new();
    let a = &world.nodes[0];
    let actor = enroll(&a.leader().unwrap(), "writer");
    let session = a.session(actor).unwrap();
    let subject = ticket(&session).id();
    session
        .act::<Notify, _>(Run::Fresh, subject, None, |w| {
            w.send_effect(intent(7))?;
            world.clocks[0].advance(Duration::from_secs(15)).unwrap();
            Ok(())
        })
        .unwrap()
        .executed()
        .unwrap();
}
