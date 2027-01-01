use super::fixtures::*;
use fund_workbench::*;
use std::{num::NonZeroU64, sync::Arc};
use worth::open::{
    CursorKey, ExecutionProfile, HomeBuilder, HomeConfig, LocalKmsProvider, ManualClock, RamDisk,
    RamMedia,
};
use worth::ops::{HomeWorker, OpsHome};
use worth::prelude::*;

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Stdio},
    time::Duration,
};
use worth::http::{HttpLimits, WorthHttpRouter, WorthHttpServer};
use worth::ops::encode_column;
use worth::platform::sso::{
    FederatedRevocationCache, HybridSigningKey, MasterKey, SecretBinding, SecretEnvelope,
    SsoAuthenticator,
};
use worth::worker::{JobAuthority, JobHost, JobOptions, JobStatus, ReadPin};

pub(super) fn scenario(
    s: &User,
    m: &Market,
    paths: u32,
    buckets: u32,
) -> Result<EntityRef<Scenario>> {
    let mut writer = s.upload_blob()?;
    writer.push(
        encode_column(&Calibration {
            equity_bps: 2000,
            fx_bps: 1000,
            correlation_bps: 5000,
            fx_delta_cents: -50_000,
        })?
        .as_bytes(),
    )?;
    let ticket = writer.commit()?;
    Ok(s.act(Calibrate {
        book: m.book,
        staged: ticket,
        paths,
        buckets,
        horizon: 10,
        seed: 7,
    })?)
}

fn open_host(
    h: &Home<FundProgram>,
    key: &mut Option<SecretEnvelope>,
) -> Result<(JobHost<FundProgram>, SsoAuthenticator)> {
    let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([9; 32]));
    let scope = KmsScope::new("fund.jobs")?;
    let binding = SecretBinding {
        home: h.home_id(),
        entity: EntityId::from_le_bytes([0; 16]),
        aspect: "fund.lease_key",
        field: "seeds",
        scope: &scope,
    };
    let signer = if let Some(envelope) = key {
        HybridSigningKey::open(&kms, binding, envelope)?
    } else {
        let (signer, sealed) = HybridSigningKey::create(&kms, binding)?;
        *key = Some(sealed);
        signer
    };
    let cache =
        FederatedRevocationCache::new([signer.verifying_key().clone()], Default::default())?;
    let auth = SsoAuthenticator::federated_to_identity_home(cache, Default::default(), "fund");
    Ok((JobHost::open(h.clone(), signer)?, auth))
}

// Each POST has its own connection. Pause just before the real completion
// reaches the reactor, after all heartbeats, downloads and uploads.
pub(super) struct Completion {
    stream: TcpStream,
    request: Vec<u8>,
}
impl Completion {
    pub(super) fn body(&self) -> Result<&[u8]> {
        let offset = self
            .request
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or("HTTP header")?
            + 4;
        self.request.get(offset..).ok_or_else(|| "HTTP body".into())
    }
    pub(super) fn deliver(self, server: &WorthHttpServer<FundProgram>) -> Result {
        let mut reactor = server.reactor()?;
        // Let a durable pack upload use the same response window as the worker.
        let timeout = Some(HttpLimits::default().read_timeout);
        let Self {
            mut stream,
            request: buf,
        } = self;
        let end = buf.len();
        let id = reactor.connect(None)?;
        let mut start = 0;
        loop {
            let mut out = Vec::new();
            let progress =
                reactor.step(id, buf.get(start..end).ok_or("bad consumption")?, &mut out)?;
            start += progress.consumed;
            stream.write_all(&out)?;
            if progress.closed || (!out.is_empty() && !progress.wants_write && !progress.needs_step)
            {
                break;
            }
            if start == end
                && !progress.needs_step
                && !progress.wants_write
                && !reactor.wait(timeout)?
            {
                return Err("HTTP response timed out".into());
            }
        }
        reactor.disconnect(id);
        Ok(())
    }
}
pub(super) fn receive(
    server: &WorthHttpServer<FundProgram>,
    listener: TcpListener,
) -> Result<Completion> {
    let timeout = Some(Duration::from_secs(10));
    loop {
        let (mut stream, _) = listener.accept()?;
        stream.set_read_timeout(timeout)?;
        stream.set_write_timeout(timeout)?;
        let mut request = Vec::new();
        (&mut stream).take(128 * 1024).read_to_end(&mut request)?;
        if request.is_empty() {
            return Err("worker stopped before completion".into());
        }
        let post = Completion { stream, request };
        if post
            .request
            .starts_with(format!("POST {} ", worth::worker::COMPLETE_PATH).as_bytes())
        {
            return Ok(post);
        }
        post.deliver(server)?;
    }
}
fn external(server: &WorthHttpServer<FundProgram>, frame: Vec<u8>) -> Result<std::process::Output> {
    Ok(drive(frame, |listener| receive(server, listener)?.deliver(server))?.1)
}
pub(super) fn drive<T>(
    frame: Vec<u8>,
    serve: impl FnOnce(TcpListener) -> Result<T>,
) -> Result<(T, std::process::Output)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_var_worker"))
        .arg(address.to_string())
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child.stdin.take().ok_or("worker pipe")?.write_all(&frame)?;
    std::thread::scope(|scope| {
        let waiter = scope.spawn(move || {
            let result = child.wait_with_output();
            drop(TcpStream::connect(address));
            result
        });
        let served = serve(listener);
        let output = waiter.join().map_err(|_| "worker wait panicked")??;
        let value = served
            .map_err(|error| format!("{error}: {}", String::from_utf8_lossy(&output.stderr)))?;
        Ok((value, output))
    })
}
#[test]
fn a_full_pipe_defers_claims_without_spending_an_attempt() -> Result {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    let h = open_at(&RamDisk::new(), clock)?;
    let s = user(&h, "lead", true)?;
    let agent = user(&h, "intraday", true)?.principal();
    let market = market(&s)?;
    order(&s, market.desk, 7, 9000)?;
    let Custody {
        jobs,
        mut worker,
        frames,
        ..
    } = Custody::open(&h, &mut None)?;
    let mut last = None;
    for _ in 0..17 {
        let subject = scenario(&s, &market, 5000, 300)?;
        let (_, id) = request_var(
            &s,
            subject,
            JobOptions {
                deadline: None,
                authority: JobAuthority::Workload(agent),
                timeout: Duration::from_secs(60),
                max_attempts: 1,
            },
            VarMode::Intraday,
        )?;
        worker.drain_due()?;
        last = Some(id);
    }
    let id = last.ok_or("no request")?;
    assert!(matches!(jobs.status(&s, id)?, JobStatus::Pending));
    drop(frames.try_recv()?);
    worker.drain_due()?;
    assert!(matches!(
        jobs.status(&s, id)?,
        JobStatus::Running { attempt: 1, .. }
    ));
    Ok(())
}

#[test]
fn real_worker_downloads_renews_packs_and_lands() -> Result {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    let h = open_at(&RamDisk::new(), clock.clone())?;
    let s = user(&h, "lead", true)?;
    let reviewer = user(&h, "reviewer", true)?;
    let agent = user(&h, "intraday", true)?.principal();
    let m = market(&s)?;
    order(&s, m.desk, 7, 9000)?;
    let scenario = scenario(&s, &m, 5000, 300)?;
    let Custody {
        jobs,
        mut worker,
        frames,
        server,
    } = Custody::open(&h, &mut None)?;
    let options = |who| JobOptions {
        deadline: None,
        authority: JobAuthority::Workload(who),
        timeout: Duration::from_secs(60),
        max_attempts: 3,
    };
    let fractional = JobOptions {
        timeout: Duration::from_nanos(1_001),
        ..options(agent)
    };
    assert!(matches!(
        request_var(&s, scenario, fractional, VarMode::Intraday),
        Err(worth::worker::Error::InvalidConfig)
    ));
    let elapsed = JobOptions {
        deadline: Some(h.clock()?),
        ..options(agent)
    };
    assert!(matches!(
        request_var(&s, scenario, elapsed, VarMode::Intraday),
        Err(worth::worker::Error::InvalidConfig)
    ));
    let (row, id) = request_var(&s, scenario, options(agent), VarMode::Intraday)?;
    worker.drain_due()?;
    let ((), result) = drive(frames.try_recv()?, |listener| {
        // Commit the first completion, then drop the connection before its receipt.
        let first = receive(&server, listener.try_clone()?)?;
        let bytes = first.body()?.to_vec();
        jobs.completions()
            .family::<ComputeIntradayVarJob>()?
            .complete(&bytes)?;
        drop(first);
        let retry = receive(&server, listener)?;
        assert_eq!(retry.body()?, bytes);
        retry.deliver(&server)
    })?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(matches!(jobs.status(&s, id)?, JobStatus::Completed { .. }));
    let pin = s.pin()?;
    assert!(matches!(pin.standing(row)?, Some(Standing::Current { .. })));
    let slice = pin.part::<VarScenarioSliceRow>(row, (10, 299))?;
    assert_eq!(
        (slice.horizon_days, slice.quantile_bucket, slice.path_count),
        (10, 299, 17)
    );
    close_signed_period(&s, &reviewer, &user(&h, "second", true)?, &m, row)?;
    #[role(name = "fund.staged", main(Read, Enter), Fund(Read, Write))]
    struct Staged;
    let staged = h.enroll("staged", Staged)?;
    let (second, id) = request_var(&s, scenario, options(staged), VarMode::Staged)?;
    OpsHome::new(&h)
        .governance()
        .protect(MAIN, BranchProtection::open().require_distinct_approver())?;
    worker.drain_due()?;
    // Lose the first delivery. Custody must reissue on its own clock.
    drop(frames.try_recv()?);
    for _ in 0..32 {
        if matches!(jobs.status(&s, id)?, JobStatus::Running { attempt: 2, .. }) {
            break;
        }
        let now = u64::try_from(h.clock()?.unix_micros())?;
        let next = worker.next_wake().ok_or("no reissue scheduled")?.get();
        clock.advance(Duration::from_micros(next.saturating_sub(now)))?;
        worker.wake();
        worker.drain_due()?;
    }
    let status = jobs.status(&s, id)?;
    assert!(
        matches!(status, JobStatus::Running { attempt: 2, .. }),
        "{status:?}"
    );
    let result = external(&server, frames.try_recv()?)?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let JobStatus::Quarantined { branch, .. } = jobs.status(&s, id)? else {
        return Err("expected intake".into());
    };
    assert!(matches!(s.pin()?.standing(second)?, Some(Standing::Open)));
    let review = review_var(&jobs, &s, branch)?;
    let approval = reviewer.branches().approve(review.proposal()?)?;
    land_var(&jobs, &s, review, &approval)?;
    assert_eq!(
        s.pin()?.part::<VarScenarioSliceRow>(second, (10, 299))?,
        slice
    );
    Ok(())
}

fn split_hedged_lot(s: &User, m: &Market) -> Result<EntityRef<Hedge>> {
    let target = order(s, m.buyer, 43, 150)?;
    let pin = s.pin()?;
    let lot = pin
        .query(Positions)?
        .rows()
        .last()
        .ok_or("missing hedge target")?
        .id()?;
    let name = pin.follow(lot)?;
    let hedge = s.act(Hedge::insert(NewHedge {
        buyer: m.desk,
        desk: m.buyer,
        target_lot: name,
    }))?;
    s.act(Trade::edit(target).allocation(Allocation::Split {
        first: 44,
        second: 45,
        first_cents: 75,
    }))?;
    Ok(hedge)
}

fn close_signed_period(
    s: &User,
    first: &User,
    second: &User,
    m: &Market,
    run: EntityRef<VarRun>,
) -> Result {
    use worth::prelude::{Accepted, DisplayFrame, IdempotencyKey};
    let quote = quote(s, m)?;
    let period = begin_period(s, run, quote, Label::new("December")?)?;
    let hedge = split_hedged_lot(s, m)?;
    let signoff = request_signoff(s, period)?;
    let mut display = s.frames()?;
    let DisplayFrame::Offered(offer) = display.poll()? else {
        return Err("missing signoff offer".into());
    };
    assert!(matches!(
        offer.shown().pin().standing(run)?,
        Some(Standing::Current { .. })
    ));
    assert!(matches!(display.accept(offer)?, Accepted::Shown));
    let head = display.shown().ok_or("no head")?.head();
    let key = IdempotencyKey::unbounded([5; 32]);
    sign(s, head, key, signoff)?;
    let before = s.branch_head()?;
    sign(s, head, key, signoff)?;
    assert_eq!(s.branch_head()?, before);
    assert!(matches!(
        s.execute(
            &s.plan((&s.review_position()?, key, RecordRiskSignoff { signoff }))?,
            None
        )
        .map_err(Refused::from),
        Err(Refused::IdempotencyConflict {})
    ));
    let plan = s.plan(CloseAccountingPeriod { period, signoff })?;
    assert_eq!(
        plan.deadline(),
        Some(Timestamp::from_unix_micros(9_000_000))
    );
    first.branches().approve(plan.proposal()?)?;
    let one = close_period(s, &plan).err().ok_or("one vote")?;
    assert_eq!(one.spec().code, "AUTHZ_QUORUM_UNMET");
    second.branches().approve(plan.proposal()?)?;
    let failure = close_period(s, &plan).err().ok_or("unexpected close")?;
    assert_eq!(failure.spec().gate_reason, Some("broken_reference"));
    assert_eq!(failure.spec().gate_subject, Some(hedge.id()));
    let pin = s.pin()?;
    assert_eq!(pin.row(period)?.state, PeriodState::Open);
    let replacement = pin
        .query(Positions)?
        .rows()
        .last()
        .ok_or("missing split lot")?
        .id()?;
    let pick = pin.follow(replacement)?;
    s.act(Hedge::edit(hedge).target_lot(pick))?;
    close_period(s, &plan)?;
    assert_eq!(s.pin()?.row(period)?.state, PeriodState::Closed);
    assert!(matches!(
        s.act(RenamePeriod {
            period,
            name: Label::new("amended")?,
        }),
        Err(ref err) if err.code() == "REL_FROZEN"
    ));
    Ok(())
}

#[test]
fn admission_stops_before_publishing_an_over_budget_family() -> Result {
    // Opening 300 one-chunk parts fits. Checking the additional 300
    // slices and two sensitivities on that same meter must stop.
    let config = HomeConfig::new(
        HomeId::from_bytes([3; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000))),
        CursorKey::new([8; 32]),
    )
    .execution(ExecutionProfile {
        managed_jobs: ExecutionBudget::bounded(
            NonZeroU64::new(550).ok_or("budget")?,
            NonZeroU64::new(16 << 20).ok_or("bytes")?,
        ),
        ..Default::default()
    });
    let (h, _) = install(HomeBuilder::<FundProgram>::new(
        RamMedia::new(&RamDisk::new()),
        config,
    ))
    .open()?;
    let s = user(&h, "manager", true)?;
    let agent = user(&h, "intraday", true)?.principal();
    let m = market(&s)?;
    order(&s, m.desk, 7, 9000)?;
    let mut c = Custody::open(&h, &mut None)?;
    let (run, _, frame) = c.dispatch(&s, &h.session(agent)?, scenario(&s, &m, 5000, 300)?)?;
    let output = external(&c.server, frame)?;
    let reason = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && reason.contains(worth::worker::COMPLETE_PATH),
        "{reason}"
    );
    assert!(matches!(s.pin()?.standing(run)?, Some(Standing::Open)));
    Ok(())
}

pub(super) struct Custody {
    pub(super) jobs: JobHost<FundProgram>,
    pub(super) server: WorthHttpServer<FundProgram>,
    pub(super) worker: HomeWorker<'static, FundProgram>,
    pub(super) frames: fund_workbench::VarFrames,
}
impl Custody {
    pub(super) fn open(home: &Home<FundProgram>, key: &mut Option<SecretEnvelope>) -> Result<Self> {
        let (jobs, auth) = open_host(home, key)?;
        let mut routes = WorthHttpRouter::new();
        let (worker, frames) = serve_var(&jobs, &mut routes)?;
        let limits = HttpLimits {
            max_body_bytes: routes.required_body_bytes(),
            ..Default::default()
        };
        let server = WorthHttpServer::new(home.clone(), routes, auth, limits)?;
        Ok(Self {
            jobs,
            server,
            worker,
            frames,
        })
    }

    pub(super) fn dispatch(
        &mut self,
        s: &User,
        agent: &User,
        scenario: EntityRef<Scenario>,
    ) -> Result<(EntityRef<VarRun>, worth::worker::JobId, Vec<u8>)> {
        let (row, id) = request_var(
            s,
            scenario,
            JobOptions {
                deadline: None,
                authority: JobAuthority::Workload(agent.principal()),
                timeout: Duration::from_secs(60),
                max_attempts: 3,
            },
            VarMode::Intraday,
        )?;
        self.worker.drain_due()?;
        let frame = self.frames.try_recv()?;
        Ok((row, id, frame))
    }
    pub(super) fn complete(&self, frame: Vec<u8>) -> Result {
        let output = external(&self.server, frame)?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    }
}

pub(super) fn stale_completion(
    c: &Custody,
    frame: Vec<u8>,
    change: impl FnOnce() -> Result,
) -> Result<Vec<u8>> {
    let (body, output) = drive(frame, |listener| {
        let post = receive(&c.server, listener)?;
        let body = post.body()?.to_vec();
        change()?;
        post.deliver(&c.server)?;
        Ok(body)
    })?;
    let reason = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && reason.contains("/jobs/complete returned 409"),
        "{reason}"
    );
    let replay = c
        .jobs
        .completions()
        .family::<ComputeIntradayVarJob>()?
        .complete(&body);
    let ended = replay.err().ok_or("accepted stale completion")?;
    assert!(matches!(ended, worth::worker::Error::JobEnded), "{ended:?}");
    let mut bytes = output.stderr;
    bytes.extend(ended.to_string().as_bytes());
    Ok(bytes)
}
