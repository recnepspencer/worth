//! Scale and crash recovery on native prefix scans, declared expiring
//! records, multi-frame paginated `worth-net` revocations, and durable SCIM
//! standing reconciliation effects.
use std::time::Duration;

use rustls::{
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    RootCertStore,
};
use worth_http::HttpAuthenticator;
use worth_net::{WorthFrame, WorthNetClient, WorthNetServer, MAX_FRAME_BYTES};
use worth_query_host::{PrincipalStatus, PurposeId, RamDisk};
use worth_sso::*;

use super::{
    federation::STALE,
    fixture::{auth, subject, Idp, Test, AUDIENCE, NOW},
    sso_world::{Front, World as SsoWorld},
    standing_batches::{open as open_on, CutOff},
    standing_catch_up::bind,
    workloads::bearer,
};

struct PeerKeys {
    cert: CertificateDer<'static>,
    key: Vec<u8>,
}

impl PeerKeys {
    fn new() -> Test<Self> {
        let made = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        Ok(Self {
            cert: made.cert.der().clone(),
            key: made.signing_key.serialize_der(),
        })
    }

    fn trusting(&self, peers: &[&PeerKeys]) -> Test<worth_net::Identity> {
        let mut roots = RootCertStore::empty();
        for peer in peers {
            roots.add(peer.cert.clone())?;
        }
        let key = PrivatePkcs8KeyDer::from(self.key.clone()).into();
        Ok(worth_net::Identity::new(
            vec![self.cert.clone()],
            key,
            roots,
        ))
    }
}

fn fetch_page(
    idp: &Idp,
    server: &mut WorthNetServer<Identity>,
    server_keys: &PeerKeys,
    client_keys: &PeerKeys,
    page: u32,
) -> Test<WorthFrame> {
    let mut client = WorthNetClient::<Identity>::new(
        client_keys.trusting(&[server_keys])?,
        "localhost".try_into()?,
        server.verifying_key(),
    )?;
    client.subscribe(watermark_page_stream(page), None)?;
    let id = server.connect()?;
    let mut response = Vec::new();
    let now = idp.home.clock()?;
    for _ in 0..16 {
        let mut request = Vec::new();
        let frames = client.step(&response, &mut request, now)?;
        if let Some(frame) = frames.into_iter().next() {
            return Ok(frame);
        }
        response.clear();
        server.step(id, &request, Some(&mut response))?;
    }
    Err(format!("watermark page {page} did not arrive").into())
}

#[test]
fn two_thousand_revocations_and_five_thousand_abandoned_ceremonies_stay_healthy_and_reclaim() -> Test
{
    let idp = Idp::new()?;
    let alice = subject(1);
    idp.idp.register_subject(alice)?;
    let mut revoked_tokens = Vec::with_capacity(2_000);
    for _ in 0..2_000 {
        let session = idp.idp.issue_session(SubjectAuth {
            ttl: Duration::from_secs(300),
            refresh_ttl: Duration::from_secs(3_600),
            ..auth(alice)
        })?;
        idp.idp.logout(session.family_id)?;
        revoked_tokens.push(session.access);
    }
    let live = idp.idp.issue_session(SubjectAuth {
        ttl: Duration::from_secs(300),
        refresh_ttl: Duration::from_secs(3_600),
        ..auth(alice)
    })?;

    // Publish watermark across multiple bounded pages — zero Error::WindowFull.
    let pages = idp.idp.publish_watermark_pages()?;
    assert!(
        pages.len() >= 4,
        "2,000 revocations must span multiple bounded pages, got {}",
        pages.len()
    );
    for (idx, page) in pages.iter().enumerate() {
        assert!(
            page.as_bytes().len() < MAX_FRAME_BYTES,
            "page {idx} exceeded 16 KiB frame cap"
        );
    }

    // Stream every page over real PQ-mTLS worth-net without PageTooLarge.
    let (srv_keys, cli_keys) = (PeerKeys::new()?, PeerKeys::new()?);
    idp.idp.register_workload(WorkloadSpec::new(
        "app-home-scale",
        WorkloadKind::Service,
        CertFingerprint::of(cli_keys.cert.as_ref()),
        PurposeId::new(7),
        AUDIENCE,
        Duration::from_secs(60),
    )?)?;
    let mut server = idp
        .idp
        .net_server(srv_keys.trusting(&[&cli_keys])?, [33; 32], 32)?;
    let cache = FederatedRevocationCache::new(
        idp.idp.ring().verifying_keys()?,
        RevocationPolicy {
            max_staleness: STALE,
        },
    )?;

    let now = idp.home.clock()?;
    let first = fetch_page(&idp, &mut server, &srv_keys, &cli_keys, 0)?;
    assert_ne!(first, WorthFrame::PageTooLarge);
    assert!(cache.apply_frame(&first, now)?.is_none());
    let missing = cache.missing_pages();
    assert_eq!(missing.len() + 1, pages.len());

    let mut applied = None;
    for page in missing {
        let frame = fetch_page(&idp, &mut server, &srv_keys, &cli_keys, page)?;
        assert_ne!(frame, WorthFrame::PageTooLarge);
        applied = cache.apply_frame(&frame, now)?;
    }
    let health = applied.ok_or("final page commits epoch atomically")?;
    assert_eq!((health.epoch, health.staleness_breached), (1, false));
    assert!(cache.missing_pages().is_empty());

    let auth_door =
        SsoAuthenticator::federated_to_identity_home(cache, TokenPolicy::HybridPqOnly, AUDIENCE);
    let live_headers = bearer(&live.access)?;
    assert!(auth_door.authenticate(&live_headers, now).is_some());
    for sample in [0usize, 500, 1_000, 1_999] {
        let token = revoked_tokens.get(sample).ok_or("revoked sample token")?;
        let headers = bearer(token)?;
        assert!(
            auth_door.authenticate(&headers, now).is_none(),
            "revoked sample {sample} must be rejected"
        );
    }

    // 2,000 revocations expire after 5 minutes and Maintenance reclaims all of them.
    idp.clock.advance(Duration::from_secs(301))?;
    let mut retired_revocations = 0usize;
    loop {
        let step = idp.home.storage().retire_expired_records(512)?;
        retired_revocations += step.rows_retired;
        if !step.more_remaining {
            break;
        }
    }
    assert!(
        retired_revocations >= 2_000,
        "expected >= 2,000 retired revocation rows, got {retired_revocations}"
    );
    assert_eq!(
        idp.home.storage().retire_expired_records(64)?.rows_retired,
        0
    );

    // 5,000 abandoned `/auth/passkey/login/begin` ceremonies expire after 5 minutes
    // and the IdentityWorker Maintenance lane reclaims every single one down to zero.
    let w = SsoWorld::open()?;
    for _ in 0..5_000 {
        let reply = w.post("/auth/passkey/login/begin", None, &[])?;
        assert_eq!(reply.status, 200);
    }
    w.clock.advance(Duration::from_secs(301))?;
    let mut worker = w.sso.identity().worker()?;
    let mut steps = 0usize;
    for _ in 0..64 {
        let ran = worker.step()?;
        if ran == 0 {
            break;
        }
        steps += ran;
    }
    assert!(
        steps >= 20,
        "Maintenance lane must sweep 5,000 ceremonies across bounded batches (ran {steps} steps)"
    );
    let after_sweep = w.app.clock()?;
    assert!(
        worker.wake_deadline().is_some_and(|at| at > after_sweep),
        "no expired ceremonies remain after Maintenance sweep"
    );
    Ok(())
}

#[test]
fn crash_between_scim_reactivation_commit_and_app_home_write_recovers_via_durable_effect() -> Test {
    let idp = Idp::new()?;
    let app_disk = RamDisk::new();
    let app_clock = CutOff::new();
    let app = open_on(&app_disk, &app_clock)?;
    let _verifier = bind(&idp.idp, &app)?;

    let user = FederatedSubject::from_principal_key(b"idp:okta:sub:user-42")
        .ok_or("valid federated subject")?;
    let key = user.principal_key();
    app.governance().register_principal(&key)?;
    let status = || Test::Ok(app.governance().find_principal(&key)?.1);

    idp.idp.apply_scim_user(
        &user,
        &ScimUserWrite::Create {
            user_name: "alice".into(),
            active: Some(true),
        },
    )?;
    idp.idp.apply_scim_user(
        &user,
        &ScimUserWrite::Update {
            user_name: None,
            active: Some(false),
        },
    )?;
    assert_eq!(
        status()?,
        PrincipalStatus::Suspended,
        "SCIM revoke suspends synchronously"
    );

    // Inject failure right after the SCIM reactivation identity commit, before
    // the App Home can accept the reactivation write.
    app_clock.cut_after(0);
    idp.idp.apply_scim_user(
        &user,
        &ScimUserWrite::Update {
            user_name: None,
            active: Some(true),
        },
    )?;
    assert_eq!(
        idp.idp.federated_principal(&user)?.1,
        PrincipalStatus::Active,
        "identity home committed reactivation"
    );
    assert_eq!(
        status()?,
        PrincipalStatus::Suspended,
        "App Home missed the initial write due to the crash"
    );

    // Advance past effect probe backoff and run IdentityWorker: the durable
    // ReconcileStanding effect drives idempotent catch_up and restores access.
    let worker_errors = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let capture = worker_errors.clone();
    let mut worker = idp.idp.worker_with_errors(move |err| {
        if let Ok(mut guard) = capture.lock() {
            guard.push(err.to_string());
        }
    })?;
    for _ in 0..16 {
        let _ = worker.step()?;
        if status()? == PrincipalStatus::Active {
            break;
        }
        let now = idp.home.clock()?;
        let wait = worker.wake_in(now).unwrap_or(Duration::from_secs(5));
        idp.clock.advance(wait.max(Duration::from_secs(1)))?;
    }
    assert!(
        worker_errors
            .lock()
            .map(|guard| guard.is_empty())
            .unwrap_or(false),
        "unexpected worker errors during recovery: {worker_errors:?}"
    );
    assert_eq!(
        status()?,
        PrincipalStatus::Active,
        "durable reconciliation effect restored App Home access"
    );
    let _ = NOW;
    Ok(())
}

/// Clock whose `wall()` advances by `step_micros` on every observation,
/// exposing any clock-skew window between `issued_at` capture and scans.
struct SteppingClock {
    base: worth_query_host::ManualClock,
    micros: std::sync::atomic::AtomicI64,
    step_micros: i64,
}

impl worth_query_host::Clock for SteppingClock {
    fn monotonic(&self) -> worth_value::MonotonicInstant {
        self.base.monotonic()
    }

    fn wall(&self) -> Result<worth_query_host::Timestamp, worth_value::Error> {
        let current = self
            .micros
            .fetch_add(self.step_micros, std::sync::atomic::Ordering::SeqCst);
        Ok(worth_query_host::Timestamp::from_unix_micros(current))
    }
}

#[test]
fn watermark_publication_uses_one_consistent_cutoff_timestamp_under_advancing_clock() -> Test {
    let clock = std::sync::Arc::new(SteppingClock {
        base: worth_query_host::ManualClock::new(worth_query_host::Timestamp::from_unix_micros(
            10_000_000,
        )),
        micros: std::sync::atomic::AtomicI64::new(10_000_000),
        step_micros: 1_000_000,
    });
    let disk = RamDisk::new();
    let config = worth_query_host::HomeConfig::new(
        crate::suite::fixture::HOME,
        clock.clone(),
        worth_query_host::CursorKey::new([78; 32]),
    );
    let (home, _) = worth_query_host::Home::<worth_sso::Identity>::open(
        worth_query_host::RamMedia::new(&disk),
        config,
    )?;
    let custody = std::sync::Arc::new(crate::suite::fixture::Custody::new()?);
    let idp = IdentityHome::open(home, custody.key_custody())?;
    let sub = subject(7);
    idp.register_subject(sub.clone())?;
    let issued = idp.issue_session(SubjectAuth {
        ttl: Duration::from_secs(3),
        refresh_ttl: Duration::from_secs(60),
        ..auth(sub)
    })?;
    idp.logout(issued.family_id)?;

    // Publish watermark while every clock read advances +1s: if `issued_at` and
    // the expiring-record scan used different clocks, the revocation could be
    // dropped while `issued_at` is still strictly before token expiry.
    let signed = idp.publish_watermark()?;
    let cache = FederatedRevocationCache::new(
        idp.ring().verifying_keys()?,
        RevocationPolicy {
            max_staleness: Duration::from_secs(60),
        },
    )?;
    let now_us = clock.micros.load(std::sync::atomic::Ordering::SeqCst);
    let check_at = worth_query_host::Timestamp::from_unix_micros(now_us);
    let health = cache.apply(&signed, check_at)?;
    let verify_at = worth_query_host::Timestamp::from_unix_micros(
        now_us.saturating_sub(i64::try_from(health.lag_micros)?),
    );
    let door =
        SsoAuthenticator::federated_to_identity_home(cache, TokenPolicy::HybridPqOnly, AUDIENCE);
    assert!(
        door.authenticate(&bearer(&issued.access)?, verify_at)
            .is_none(),
        "revoked token must be rejected at delta's own issued_at timestamp"
    );
    Ok(())
}
