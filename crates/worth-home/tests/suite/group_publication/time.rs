//! Force a wait on either side of sealing without sleeping or polling the wall.
use super::*;
use crate::suite::effect_ledger;
use std::sync::atomic::{AtomicBool, Ordering};
use worth_authz::{
    AuthChallenge, AuthChallengePolicy, AuthenticatedEvent, FreshAuthIssuer, FreshAuthRefusal,
    FreshAuthRequest, FreshAuthenticator, IntentDigest,
};
use worth_home::{HomeConfig, ReleaseFence};
use worth_id::HomeId;
use worth_relational::DriverOutcome;
use worth_value::{ManualClock, MonotonicInstant};

struct Paused {
    time: Arc<ManualClock>,
    gate: Gate,
    failed: AtomicBool,
}

impl Clock for Paused {
    fn monotonic(&self) -> MonotonicInstant {
        self.time.monotonic()
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        self.gate.pass();
        if self.failed.load(Ordering::SeqCst) {
            return Err(worth_value::Error::OutOfRange { what: "wall" });
        }
        self.time.wall()
    }
}

fn setup() -> (Home, Arc<Paused>) {
    let source = Arc::new(Paused {
        time: clock(),
        gate: Gate::default(),
        failed: AtomicBool::new(false),
    });
    let cfg = HomeConfig::new(HomeId::from_bytes([9; 16]), source.clone());
    let home = Home::open(RamMedia::new(&RamDisk::new()), schema(), cfg)
        .unwrap()
        .0;
    (home, source)
}

const END: Timestamp = Timestamp::from_unix_micros(6_000_000);
const WAITS: [u64; 3] = [4_999_999, 5_000_000, 5_000_001];

struct Device;
impl FreshAuthenticator for Device {
    type Credential = u64;
    fn authenticate(&self, _: FreshAuthRequest<'_>, nonce: &u64) -> Option<AuthenticatedEvent> {
        Some(AuthenticatedEvent::new(
            *nonce,
            Timestamp::from_unix_micros(1_000_000),
        ))
    }
}

fn stepped(home: &Home, single: bool) -> Tx {
    let device = FreshAuthIssuer::new(Device);
    let policy = AuthChallengePolicy::new(4_999_999).trusting(&device);
    let policy = if single { policy.single_use() } else { policy };
    let actor = principal(1);
    let intent = IntentDigest::new([1; 32]);
    let target = GrantTarget::Branch(MAIN);
    let proof = device.issue(&91, actor, intent, [target]).unwrap();
    let challenge = AuthChallenge::new(actor, intent, target);
    let admission = policy
        .admit(&proof, &challenge, home.clock().unwrap(), |_| false)
        .unwrap();
    let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
    tx.spend_fresh_auth(actor, intent, admission).unwrap();
    tx
}

#[test]
fn queued_renewal_observation_and_both_proof_modes_age_behind_the_locked_writer() {
    for elapsed in WAITS {
        let (home, source) = setup();
        let subject = fixture(&home)[0];
        let mut leader = home.begin(MAIN, None).unwrap();
        label(&mut leader, "writer", 1);
        // An actorless delta's only sample is after splice, with MAIN and
        // the writer held. Followers must be able to seal and queue here.
        source.gate.arm();
        let owner = home.clone();
        let lead = spawn(move || owner.commit(leader));
        source.gate.await_parked();
        let lease = enqueue(&home, renewal(&home, subject));
        let mut observation = home.begin(MAIN, None).unwrap();
        let slot = Arc::new(ObservationRevision::new("bearing", subject, 1));
        observation.require_observation(&slot, END).unwrap();
        let observed = enqueue(&home, observation);
        let proofs = [false, true].map(|single| enqueue(&home, stepped(&home, single)));
        source.time.advance(Duration::from_micros(elapsed)).unwrap();
        source.gate.release();
        assert!(lead.finish("leader").is_committed());
        let timely = elapsed < 5_000_000;
        let result = lease.finish("renewal");
        assert_eq!(result.is_committed(), timely);
        let observation = observed.finish("observation");
        assert_eq!(observation.is_committed(), timely);
        if !timely {
            assert!(matches!(
                result,
                CommitOutcome::ProvenNoEffect(Error::LeaseChanged)
            ));
            assert!(matches!(
                observation,
                CommitOutcome::ProvenNoEffect(Error::Conflict(
                    ConflictReason::ObservationUnavailable
                ))
            ));
        }
        for proof in proofs {
            let result = proof.finish("proof");
            assert_eq!(result.is_committed(), timely);
            if !timely {
                assert!(matches!(
                    result,
                    CommitOutcome::ProvenNoEffect(Error::Authz(
                        worth_authz::Error::FreshAuthRefused {
                            refusal: FreshAuthRefusal::Stale
                        }
                    ))
                ));
            }
        }
    }
}

#[test]
fn the_last_revision_lock_precedes_the_observation_sample() {
    for elapsed in WAITS {
        let (holder, source) = setup();
        let gate = Arc::new(Gate::default());
        let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
        let time = clock();
        let home = Home::open_shared(media, schema(), config(&time)).unwrap().0;
        let slot = Arc::new(ObservationRevision::new("location", principal(3), 1));
        let observe = |home: &Home| {
            let mut tx = home.begin(MAIN, None).unwrap();
            tx.require_observation(&slot, END).unwrap();
            tx
        };
        let first = observe(&holder);
        let second = observe(&home);
        source.gate.arm();
        let held = spawn(move || holder.commit(first));
        source.gate.await_parked();
        let lead = pause(&home, &gate);
        let mut waiting = enqueue(&home, second);
        gate.release();
        assert!(lead.finish("leader").is_committed());
        let timer = SystemClock::default();
        let start = timer.monotonic();
        while home.queued_commits() != 0 {
            assert!(timer.monotonic().saturating_duration_since(start) < DEADLOCK);
            std::thread::yield_now();
        }
        assert!(!waiting.finished());
        time.advance(Duration::from_micros(elapsed)).unwrap();
        source.gate.release();
        assert!(held.finish("slot owner").is_committed());
        assert_eq!(
            waiting.finish("waiting observation").is_committed(),
            elapsed < 5_000_000
        );
    }
}

#[test]
fn a_clock_outage_cannot_seize_a_lease_fire_work_or_disclose() {
    let (home, source) = setup();
    let subject = fixture(&home)[0];
    let actor = principal(1);
    let mut takeover = home.begin(MAIN, Some(actor.into())).unwrap();
    let renewal = renewal(&home, subject);
    let issued = home.view(MAIN, actor, None).unwrap();
    let provider = effect_ledger::provider(DriverOutcome::Completed);
    effect_ledger::enqueue(&home, 381);
    source.time.advance(Duration::from_secs(6)).unwrap();
    source.failed.store(true, Ordering::SeqCst);
    assert_eq!(home.clock(), Err(Error::TimeUnavailable));
    assert!(matches!(
        home.view(MAIN, actor, None),
        Err(Error::TimeUnavailable)
    ));
    assert_eq!(
        home.release_after(ReleaseFence::Views(&[&issued]), None, || Ok::<_, Error>(())),
        Err(Error::TimeUnavailable)
    );
    assert!(matches!(home.fire_due(MAIN), Err(Error::TimeUnavailable)));
    assert_eq!(
        home.drive_effects(&provider, 1),
        Err(Error::TimeUnavailable)
    );
    assert!(provider.sent.lock().unwrap().is_empty());
    assert_eq!(
        home.acquire_lease(
            &mut takeover,
            subject,
            actor,
            Some(1),
            Duration::from_secs(3)
        ),
        Err(Error::TimeUnavailable)
    );
    assert!(matches!(
        home.commit(renewal),
        CommitOutcome::ProvenNoEffect(Error::TimeUnavailable)
    ));
    home.checkpoint().unwrap();
    source.failed.store(false, Ordering::SeqCst);
    assert_eq!(
        home.view(MAIN, actor, None)
            .unwrap()
            .lease(subject)
            .unwrap()
            .unwrap()
            .revision,
        1
    );
}

#[test]
fn coverage_delay_is_charged_to_the_provider_lease() {
    for elapsed in [29_999_999, 30_000_000, 30_000_001] {
        let gate = Arc::new(Gate::default());
        let media = GatedMedia::new(&RamDisk::new(), Gated::WalSync, &gate);
        let time = clock();
        let home = Home::open_shared(media, schema(), config(&time)).unwrap().0;
        effect_ledger::enqueue(&home, 707);
        let provider = Arc::new(effect_ledger::provider(DriverOutcome::Completed));
        gate.arm();
        let driver = provider.clone();
        let call = spawn(move || home.drive_effects(&*driver, 1));
        gate.await_parked();
        time.advance(Duration::from_micros(elapsed)).unwrap();
        gate.release();
        let report = call.finish("driver").unwrap();
        assert_eq!(report.dispatched, usize::from(elapsed < 30_000_000));
        assert_eq!(provider.sent.lock().unwrap().len(), report.dispatched);
    }
}

#[test]
fn upload_refusal_survives_a_lease_already_aborted_at_publication() {
    use std::sync::Mutex;
    use worth_store::LeaseId;

    struct Interrupted(Arc<ManualClock>, Mutex<Option<(Home, LeaseId)>>);
    impl Clock for Interrupted {
        fn monotonic(&self) -> MonotonicInstant {
            self.0.monotonic()
        }
        fn wall(&self) -> Result<Timestamp, worth_value::Error> {
            let mut pending = self.1.lock().unwrap();
            if pending
                .as_ref()
                .is_some_and(|(home, _)| home.blobs().open_leases() > 0)
            {
                let (home, lease) = pending.take().unwrap();
                home.blobs().abort_staged(lease).unwrap();
                return Err(worth_value::Error::OutOfRange { what: "wall" });
            }
            self.0.wall()
        }
    }

    let time = Arc::new(Interrupted(clock(), Mutex::new(None)));
    let cfg = HomeConfig::new(HomeId::from_bytes([9; 16]), time.clone());
    let home = Home::open(RamMedia::new(&RamDisk::new()), schema(), cfg)
        .unwrap()
        .0;
    let prior = home.stage_blob().unwrap();
    let next = LeaseId::new(prior.lease().get() + 1);
    prior.abort().unwrap();
    *time.1.lock().unwrap() = Some((home.clone(), next));
    assert!(matches!(
        home.begin_upload(principal(1)),
        Err(Error::TimeUnavailable)
    ));
    assert!(time.1.lock().unwrap().is_none());
    assert_eq!(home.blobs().open_leases(), 0);
}

#[test]
fn staging_after_close_reports_the_fence_and_releases_the_writer() {
    let (home, _) = setup();
    home.close().unwrap();
    assert!(matches!(home.stage_blob(), Err(Error::HomeClosed)));
    assert_eq!(home.blobs().open_leases(), 0);
    assert_eq!(home.blobs().active_holders(), 0);
}

#[test]
fn a_system_commit_waiting_after_seal_must_pass_its_gate_at_the_writers_instant() {
    use crate::suite::fixture::NODE;
    use crate::suite::governed::{govern, item, schema, NAME, NO_BAD, POLICY};
    use worth_relational::{BranchPolicyDecl, GateDecl, GateRefusal, InvariantScope};

    let check = GateDecl::new(
        (NO_BAD, NODE),
        &[NAME],
        |_| Ok(InvariantScope::Changed),
        |landing, _, _, _| {
            if landing.now >= END {
                return Err(GateRefusal::default());
            }
            Ok(())
        },
    );
    let schema = schema(BranchPolicyDecl::new(POLICY).gate(check), None);
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
    let time = clock();
    let home = Home::open_shared(media, schema, config(&time)).unwrap().0;
    govern(&home, MAIN);
    let before = home.branch(MAIN).unwrap().head();
    let mut tx = home.begin(MAIN, None).unwrap();
    item(&mut tx, "waiver", 1).unwrap();

    let leader = pause(&home, &gate);
    let follower = enqueue(&home, tx);
    time.advance(Duration::from_secs(5)).unwrap();
    gate.release();
    let committed = leader.finish("leader").into_result().unwrap();
    assert!(matches!(
        follower.finish("expired waiver"),
        CommitOutcome::ProvenNoEffect(Error::GateRefused { gate: NO_BAD, .. })
    ));
    assert_eq!(home.branch(MAIN).unwrap().head(), before);
    assert_eq!(home.last_lsn().get(), committed.lsn());
}

mod revert;
