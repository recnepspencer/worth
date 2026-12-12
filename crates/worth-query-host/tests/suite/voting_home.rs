use super::effects_and_schedules::{builder, enroll, intent, ticket, Notify, Ops};
use super::fixture::{clock, HOME};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use worth_query_host::{
    Acted, CampaignStatus, DirectoryMode, Dispatch, DriverOutcome, EffectDriver, EffectIntent,
    EffectState, Error, FencedProvider, IdempotencyKey, ManualClock, Probe, ProviderFence,
    ReconcileOutcome, Run, RunKey, Session, VoterDeployment, VoterPort, VotingHome,
};

const MEMBERS: [[u8; 32]; 3] = [[1; 32], [2; 32], [3; 32]];
fn witnessed(site: VoterDeployment, i: usize, disk: &worth_store::RamDisk) -> VoterDeployment {
    use worth_store::{RamMedia, VoterWitness};
    let media = RamMedia::new(disk);
    let seeds = [[34; 32], [35; 32], [36; 32]];
    let witness = if disk.contents("continuity").is_some() {
        VoterWitness::open(media)
    } else {
        VoterWitness::enroll(media, seeds[i])
    }
    .unwrap();
    site.with_witness(witness, seeds.map(VoterWitness::derive_pin))
}

struct World {
    nodes: [VotingHome<Ops>; 3],
    clocks: [Arc<ManualClock>; 3],
    offline: Arc<AtomicBool>,
    lose_append: Arc<AtomicBool>,
    replay_read: Arc<AtomicBool>,
    lose_reply: Arc<AtomicBool>,
    _ports: Arc<Mutex<Vec<Arc<VoterPort>>>>,
}
impl World {
    fn new() -> Self {
        Self::build(None)
    }
    fn build(cap: Option<u64>) -> Self {
        Self::network(cap, |_, _| true)
    }
    fn network(
        cap: Option<u64>,
        allow: impl Fn(usize, usize) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self::configured(cap, allow, [clock(), clock(), clock()])
    }
    fn configured(
        cap: Option<u64>,
        allow: impl Fn(usize, usize) -> bool + Send + Sync + 'static,
        clocks: [Arc<ManualClock>; 3],
    ) -> Self {
        let allow = Arc::new(allow);
        let ports: Arc<Mutex<Vec<Arc<VoterPort>>>> = Arc::default();
        let offline = Arc::new(AtomicBool::new(false));
        let lose_append = Arc::new(AtomicBool::new(false));
        let lose_reply = Arc::new(AtomicBool::new(false));
        let replay_read = Arc::new(AtomicBool::new(false));
        let nodes = std::array::from_fn(|i| {
            let permit = allow.clone();
            let links = Arc::downgrade(&ports);
            let partition = offline.clone();
            let lose = lose_append.clone();
            let drop_response = lose_reply.clone();
            let replay = replay_read.clone();
            let last = Mutex::new(None::<Vec<u8>>);
            let (site, port) = VoterDeployment::new(
                [8; 32],
                MEMBERS,
                MEMBERS[i],
                DirectoryMode::CreateOnly,
                move |peer, bytes| {
                    let j = MEMBERS.iter().position(|m| *m == peer)?;
                    if !permit(i, j) {
                        return None;
                    }
                    if (i == 0 || j == 0) && partition.load(Ordering::Acquire) {
                        return None;
                    }
                    // A heartbeat carries no entry. Partition only once the
                    // first nonempty append has reached local full sync.
                    if i == 0 && lose.load(Ordering::Acquire) && bytes.len() > 109 {
                        partition.store(true, Ordering::Release);
                        return None;
                    }
                    let port = links.upgrade()?.lock().unwrap()[j].clone();
                    if i == 0 && bytes.len() > 109 && drop_response.load(Ordering::Acquire) {
                        // Deliver exactly one remote copy, to the candidate
                        // whose inherited log the test will inspect.
                        if j != 1 {
                            return None;
                        }
                        port.receive(MEMBERS[i], bytes)?;
                        partition.store(true, Ordering::Release);
                        return None;
                    }
                    if i == 0 && bytes.len() == 109 {
                        if replay.load(Ordering::Acquire) {
                            return last.lock().unwrap().clone();
                        }
                        let response = port.receive(MEMBERS[i], bytes);
                        last.lock().unwrap().clone_from(&response);
                        return response;
                    }
                    port.receive(MEMBERS[i], bytes)
                },
            );
            let site = if let Some(cap) = cap {
                site.retain_archive(cap)
            } else {
                site
            };
            ports.lock().unwrap().push(Arc::new(port));
            let site = witnessed(site, i, &worth_store::RamDisk::new());
            builder(&clocks[i]).open_voter(site).unwrap()
        });
        let world = Self {
            nodes,
            clocks,
            offline,
            lose_append,
            replay_read,
            lose_reply,
            _ports: ports,
        };
        world.elect(0);
        world
    }
    fn elect(&self, i: usize) {
        assert_eq!(self.nodes[i].campaign().unwrap(), CampaignStatus::Ready);
    }
}
fn notify(
    session: &Session<Ops>,
    subject: worth_query_host::EntityId,
    request: u8,
) -> Result<Acted<()>, Error> {
    session.act::<Notify, _>(
        Run::Keyed {
            key: RunKey::unbounded([9; 32]),
            request: [request; 32],
        },
        subject,
        None,
        |w| w.send_effect(intent(7)),
    )
}
#[test]
fn superseded_local_append_never_reaches_pins_or_keyed_replay() {
    let world = World::new();
    let [a, b, _] = &world.nodes;
    let home = a.leader().unwrap();
    let actor = enroll(&home, "operator");
    let session = a.session(actor).unwrap();
    let row = ticket(&session);
    let pin = session.pin().unwrap();
    a.synchronize().unwrap();
    world.lose_append.store(true, Ordering::Release);
    assert!(matches!(
        notify(&session, row.id(), 4),
        Ok(Acted::Indeterminate(_))
    ));
    let orphan = a.status().unwrap().store;
    assert_eq!(orphan.committed.lsn + 1, orphan.last_durable.lsn);
    assert!(pin.row(row).is_err());
    assert!(home.governance().register_principal(b"old").is_err());
    assert!(home.effects().due_effects(1).is_err());
    assert!(home.tick_schedules(worth_query_host::MAIN).is_err());
    world.elect(1);
    let replacement = b.status().unwrap().store.committed;
    assert_eq!(orphan.last_durable.lsn, replacement.lsn);
    assert_ne!(orphan.last_durable.term, replacement.term);
    assert_ne!(orphan.last_durable.digest, replacement.digest);
    let current = b.session(actor).unwrap();
    let (_, committed) = notify(&current, row.id(), 4).unwrap().executed().unwrap();
    assert_eq!(u64::from(committed.stamp().epoch().get()), replacement.term);
    world.offline.store(false, Ordering::Release);
    world.lose_append.store(false, Ordering::Release);
    b.synchronize().unwrap();
    assert_eq!(
        a.status().unwrap().store.committed,
        b.status().unwrap().store.committed
    );
    world.elect(0);
    assert!(session.pin().is_err());
    let fresh = a.session(actor).unwrap();
    assert!(
        matches!(notify(&fresh,row.id(),4),Ok(Acted::Replayed{stamp,..}) if stamp==committed.stamp())
    );
    assert!(matches!(notify(&fresh, row.id(), 5), Ok(Acted::Conflict)));
    let other = enroll(&a.leader().unwrap(), "other");
    assert!(matches!(
        notify(&a.session(other).unwrap(), row.id(), 4),
        Ok(Acted::Conflict)
    ));
}

#[derive(Default)]
struct Provider {
    fence: Mutex<u64>,
    accepted: Mutex<Vec<IdempotencyKey>>,
    sent: Mutex<Vec<(u64, IdempotencyKey)>>,
    confirm: AtomicBool,
    registered: AtomicBool,
    close: AtomicBool,
    skip: AtomicBool,
}
impl FencedProvider for Provider {
    fn register(&self, f: &ProviderFence) -> bool {
        assert_eq!((f.home(), f.destination()), (HOME, 7));
        let mut term = self.fence.lock().unwrap();
        if f.term() < *term || !self.registered.load(Ordering::Acquire) {
            return false;
        }
        *term = f.term();
        true
    }
}
impl Provider {
    fn accept(&self, term: u64, key: IdempotencyKey) -> bool {
        let fence = self.fence.lock().unwrap();
        if term != *fence {
            return false;
        }
        let mut accepted = self.accepted.lock().unwrap();
        if !accepted.contains(&key) {
            accepted.push(key)
        }
        true
    }
}
impl EffectDriver for Provider {
    fn dispatch(&self, send: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        let term = send.attempt().fence().unwrap().term();
        self.sent.lock().unwrap().push((term, *send.key()));
        if !self.skip.load(Ordering::Acquire) {
            assert!(self.accept(term, *send.key()));
        }
        if self.skip.load(Ordering::Acquire) {
            DriverOutcome::Uncertain
        } else {
            DriverOutcome::Accepted
        }
    }
    fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome {
        assert_eq!(
            probe.attempt().fence().unwrap().term(),
            *self.fence.lock().unwrap()
        );
        if self.confirm.load(Ordering::Acquire)
            && self.accepted.lock().unwrap().contains(probe.key())
        {
            ReconcileOutcome::Confirmed
        } else if self.close.load(Ordering::Acquire) && self.accepted.lock().unwrap().is_empty() {
            ReconcileOutcome::ProvenNotExecuted
        } else {
            ReconcileOutcome::StillUncertain
        }
    }
}
#[test]
fn fenced_dispatch_reconciles_one_stable_key_and_only_retries_closed_attempts() {
    for skip in [false, true] {
        let world = World::new();
        let [a, b, _] = &world.nodes;
        let home = a.leader().unwrap();
        let actor = enroll(&home, "writer");
        let session = a.session(actor).unwrap();
        let subject = ticket(&session).id();
        notify(&session, subject, 1).unwrap().executed().unwrap();
        let provider = Provider::default();
        provider.skip.store(skip, Ordering::Release);
        assert!(home.effects().drive_effects(&provider, 1).is_err());
        assert_eq!(a.drive_effects(7, &provider, 1).unwrap().dispatched, 0);
        assert!(provider.sent.lock().unwrap().is_empty());
        provider.registered.store(true, Ordering::Release);
        assert_eq!(a.drive_effects(7, &provider, 1).unwrap().dispatched, 1);
        a.synchronize().unwrap();
        world.offline.store(true, Ordering::Release);
        world.elect(1);
        world.clocks[1].advance(Duration::from_secs(10)).unwrap();
        let tick = || world.clocks[1].advance(Duration::from_secs(3)).unwrap();
        tick();
        assert_eq!(b.drive_effects(7, &provider, 1).unwrap().reconciled, 1);
        assert!(!provider.accept(1, intent(7).key(HOME)));
        assert_eq!(provider.sent.lock().unwrap().len(), 1);
        if skip {
            provider.close.store(true, Ordering::Release);
            tick();
            assert_eq!(b.drive_effects(7, &provider, 1).unwrap().reconciled, 1);
            tick();
            provider.skip.store(false, Ordering::Release);
            assert_eq!(b.drive_effects(7, &provider, 1).unwrap().dispatched, 1);
        }
        provider.confirm.store(true, Ordering::Release);
        tick();
        assert_eq!(b.drive_effects(7, &provider, 1).unwrap().reconciled, 1);
        assert_eq!(provider.sent.lock().unwrap().len(), 1 + usize::from(skip));
        assert_eq!(*provider.accepted.lock().unwrap(), [intent(7).key(HOME)]);
        let answer = notify(&b.session(actor).unwrap(), subject, 1).unwrap();
        assert!(
            matches!(answer,Acted::Replayed{effects,..} if effects[0].state()==EffectState::Completed)
        );
    }
}

mod authority;
mod availability;
mod hard_lessons;
mod outages;
mod retention;
mod slow_calls;

#[test]
fn majority_append_without_reply_is_replayed_once_after_barrier() {
    let world = World::new();
    let [a, b, _] = &world.nodes;
    let home = a.leader().unwrap();
    let actor = enroll(&home, "operator");
    let session = a.session(actor).unwrap();
    let row = ticket(&session);
    a.synchronize().unwrap();
    world.lose_reply.store(true, Ordering::Release);
    assert!(matches!(
        notify(&session, row.id(), 1),
        Ok(Acted::Indeterminate(_))
    ));
    let stored = b.status().unwrap().store;
    assert_eq!(stored.last_durable, a.status().unwrap().store.last_durable);
    assert_eq!(stored.last_durable.lsn, stored.committed.lsn + 1);
    world.elect(1);
    let retry = notify(&b.session(actor).unwrap(), row.id(), 1).unwrap();
    assert!(
        matches!(retry,Acted::Replayed{stamp,effects,..} if stamp.seq().get()==stored.last_durable.lsn && effects.len()==1)
    );
    assert_eq!(
        b.status().unwrap().store.committed.lsn,
        stored.last_durable.lsn + 1
    );
}
