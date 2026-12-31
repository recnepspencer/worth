use super::*;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Stdio},
    time::Duration,
};
use worth_http::{HttpLimits, WorthHttpRouter, WorthHttpServer};
use worth_jobs::{JobAuthority, JobHost, JobOptions, JobStatus, ReadPin};
use worth_query_decl::encode_column;
use worth_query_host::{KmsScope, LocalKmsProvider, SnapshotRead, Standing};
use worth_sso::{
    FederatedRevocationCache, HybridSigningKey, MasterKey, SecretBinding, SsoAuthenticator,
};

fn scenario(s: &User, m: &Market) -> Result<EntityRef<Scenario>> {
    let mut writer = s.blob_writer()?;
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
    Ok(s.act::<Calibrate, _>(Run::Fresh, m.book.id(), None, |d| {
        let id = d.insert(Scenario {
            book: m.book,
            calibration: None,
            paths: 5000,
            buckets: 300,
            horizon: 10,
            seed: 7,
        })?;
        d.attach_blob(id, Scenario::CALIBRATION, ticket)?;
        Ok(id)
    })?
    .executed()?
    .0)
}

fn host(h: &Home<FundProgram>) -> Result<(JobHost<FundProgram>, SsoAuthenticator)> {
    let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([9; 32]));
    let scope = KmsScope::new("fund.jobs")?;
    let binding = SecretBinding {
        home: h.home_id(),
        entity: EntityId::from_le_bytes([0; 16]),
        aspect: "fund.lease_key",
        field: "seeds",
        scope: &scope,
    };
    let (signer, _sealed) = HybridSigningKey::create(&kms, binding)?;
    let cache =
        FederatedRevocationCache::new([signer.verifying_key().clone()], Default::default())?;
    let auth = SsoAuthenticator::federated_to_identity_home(cache, Default::default(), "fund");
    Ok((JobHost::open(h.clone(), signer)?, auth))
}

// Drive WORTH's HTTP reactor on a loopback socket. The worker sends one
// request per connection. A final empty connection shuts down this fixture.
fn listen(server: &WorthHttpServer<FundProgram>, listener: TcpListener) -> Result {
    let mut reactor = server.reactor()?;
    let timeout = Some(Duration::from_secs(10));
    loop {
        let (mut stream, _) = listener.accept()?;
        stream.set_read_timeout(timeout)?;
        stream.set_write_timeout(timeout)?;
        let mut buf = Vec::new();
        (&mut stream).take(128 * 1024).read_to_end(&mut buf)?;
        let end = buf.len();
        if end == 0 {
            return Ok(());
        }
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
    }
}
fn external(server: &WorthHttpServer<FundProgram>, frame: Vec<u8>) -> Result<std::process::Output> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_var_worker"))
        .arg(address.to_string())
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child.stdin.take().ok_or("worker pipe")?.write_all(&frame)?;
    std::thread::scope(|scope| -> Result<std::process::Output> {
        let handle = scope.spawn(|| listen(server, listener).map_err(|e| e.to_string()));
        let output = child.wait_with_output()?;
        let wake = TcpStream::connect(address);
        drop(wake);
        handle.join().map_err(|_| "reactor panicked")??;
        Ok(output)
    })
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
    let scenario = scenario(&s, &m)?;
    let (jobs, auth) = host(&h)?;
    let mut routes = WorthHttpRouter::new();
    let (mut worker, frames) = serve_var(&jobs, &mut routes)?;
    let limits = HttpLimits {
        max_body_bytes: routes.required_body_bytes(),
        ..Default::default()
    };
    let server = WorthHttpServer::new(h.clone(), routes, auth, limits)?;
    let options = |who| JobOptions {
        authority: JobAuthority::Workload(who),
        timeout: Duration::from_secs(60),
        max_attempts: 3,
    };
    let (row, id) = request_var(&jobs, &s, scenario, options(agent), VarMode::Intraday)?;
    worker.drain_due()?;
    let result = external(&server, frames.try_recv()?)?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(matches!(jobs.status(&s, id)?, JobStatus::Completed { .. }));
    let pin = s.pin()?;
    assert!(matches!(pin.standing(row)?, Some(Standing::Current(_))));
    let slice = pin.part::<VarScenarioSliceRow>(row, (10, 299))?;
    assert_eq!(
        (slice.horizon_days, slice.quantile_bucket, slice.path_count),
        (10, 299, 17)
    );
    let g = h.governance();
    close_signed_period(&s, &reviewer, &user(&h, "second", true)?, &m, row)?;
    let staged = h.govern(|tx| tx.set_principal(b"staged", true))?.0;
    for (key, target, rights) in [
        (
            b"origin".as_slice(),
            GrantTarget::Branch(MAIN),
            [Ability::Read, Ability::Enter],
        ),
        (
            b"scope",
            GrantTarget::Scope(ScopeKey::DEFAULT),
            [Ability::Read, Ability::Write],
        ),
    ] {
        h.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(key),
                staged,
                Rights::of(&rights),
                target,
            ))
        })?;
    }
    let (second, id) = request_var(&jobs, &s, scenario, options(staged), VarMode::Staged)?;
    g.protect(
        MAIN,
        worth_query_decl::BranchProtection::open().require_distinct_approver(),
    )?;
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
    assert!(matches!(
        s.pin()?.standing(second)?,
        Some(Standing::Open { .. })
    ));
    let review = review_var(&jobs, &s, branch)?;
    let approval = reviewer.branches().approve(review.proposal())?;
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
    let name = pin.named::<LotNames>(lot)?;
    let (hedge, _) = s
        .act::<BookHedge, _>(Run::Fresh, m.desk.id(), None, |d| {
            d.insert(
                NewHedge {
                    buyer: m.desk,
                    desk: m.buyer,
                    target_lot: name,
                }
                .build()?,
            )
        })?
        .executed()?;
    s.act::<TradeOrder, _>(Run::Fresh, target.id(), None, |d| {
        d.set(
            target,
            Trade::ALLOCATION,
            Allocation::Split {
                first: 44,
                second: 45,
                first_cents: 75,
            },
        )
    })?
    .executed()?;
    Ok(hedge)
}

fn close_signed_period(
    s: &User,
    first: &User,
    second: &User,
    m: &Market,
    run: EntityRef<VarRun>,
) -> Result {
    use worth_query_host::{Accepted, Acted, DisplayFrame, RunKey};
    let quote = quote(s, m)?;
    let period = begin_period(s, run, quote, Label::new("December")?)?;
    let hedge = split_hedged_lot(s, m)?;
    let signoff = request_signoff(s, period)?;
    let mut display = s.live_display()?;
    let DisplayFrame::Offered(offer) = display.poll()? else {
        return Err("missing signoff offer".into());
    };
    assert!(matches!(
        offer.shown().pin().standing(run)?,
        Some(Standing::Current(_))
    ));
    assert!(matches!(display.accept(offer)?, Accepted::Shown));
    let head = display.shown().ok_or("no head")?.head();
    let key = RunKey::unbounded([5; 32]);
    assert!(matches!(
        s.act_reviewed::<RecordRiskSignoff, _>(head, key, signoff.id(), None, |_| Ok(())),
        Err(Error::Unsupported { .. })
    ));
    sign(s, head, key, signoff)?.executed()?;
    assert!(matches!(
        sign(s, head, key, signoff)?,
        Acted::Replayed { .. }
    ));
    let plan = s.preview_action(period.id(), CloseAccountingPeriod { signoff })?;
    assert_eq!(
        plan.deadline(),
        Some(Timestamp::from_unix_micros(9_000_000))
    );
    first.branches().approve(plan.proposal())?;
    let one = close_period(s, &plan).err().ok_or("one vote")?;
    assert_eq!(one.spec().code, "AUTHZ_QUORUM_UNMET");
    second.branches().approve(plan.proposal())?;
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
    let pick = pin.named::<LotNames>(replacement)?;
    s.act::<BookHedge, _>(Run::Fresh, hedge.id(), None, |d| {
        d.set(hedge, Hedge::TARGET_LOT, pick)
    })?
    .executed()?;
    close_period(s, &plan)?.executed()?;
    assert_eq!(s.pin()?.row(period)?.state, PeriodState::Closed);
    assert!(matches!(
        s.act::<RenamePeriod, _>(Run::Fresh, period.id(), None, |d| d.set(
            period,
            AccountingPeriod::NAME,
            Label::new("amended")?
        )),
        Err(Error::Frozen { .. })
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
    .execution(worth_query_host::ExecutionProfile {
        managed_jobs: ExecutionBudget::bounded(
            NonZeroU64::new(550).ok_or("budget")?,
            NonZeroU64::new(16 << 20).ok_or("bytes")?,
        ),
        ..Default::default()
    });
    let (h, _) = install(Home::<FundProgram>::builder(
        RamMedia::new(&RamDisk::new()),
        config,
    ))
    .open()?;
    let s = user(&h, "manager", true)?;
    let agent = user(&h, "intraday", true)?.principal();
    let m = market(&s)?;
    order(&s, m.desk, 7, 9000)?;
    let (jobs, auth) = host(&h)?;
    let mut routes = WorthHttpRouter::new();
    let (mut worker, frames) = serve_var(&jobs, &mut routes)?;
    let limits = HttpLimits {
        max_body_bytes: routes.required_body_bytes(),
        ..Default::default()
    };
    let server = WorthHttpServer::new(h.clone(), routes, auth, limits)?;
    let (run, _) = request_var(
        &jobs,
        &s,
        scenario(&s, &m)?,
        JobOptions {
            authority: JobAuthority::Workload(agent),
            timeout: Duration::from_secs(60),
            max_attempts: 3,
        },
        VarMode::Intraday,
    )?;
    worker.drain_due()?;
    let output = external(&server, frames.try_recv()?)?;
    let reason = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && reason.contains(worth_jobs::COMPLETE_PATH),
        "{reason}"
    );
    assert!(matches!(
        s.pin()?.standing(run)?,
        Some(Standing::Open { .. })
    ));
    Ok(())
}
