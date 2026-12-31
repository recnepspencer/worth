//! Ask, publish, recover and download through the same public doors as a worker.
use super::http::server;
use super::staging_world::{feature, Import, Staging};
use super::worker_control::{post, Artifact};
use super::world::{
    config, quoted, Asks, Desk, Edit, Quote, Render, Sheet, Test, World, HOME, LEASE, SCOPE,
};
use std::{fs, num::NonZeroU64, path::Path, time::Duration};
use worth_http::WorthHttpServer;
use worth_jobs::{
    Error, Heartbeat, JobAuthority, JobDownload, JobHost, JobId, JobInput, JobOptions, JobStatus,
    LeasedJob, SignedJobLease, WorthJob, DOWNLOAD_PATH, MAX_DOWNLOAD_BYTES,
};
use worth_query_decl::{EntityRef, Timestamp};
use worth_query_host::{
    BranchId, DirectoryMode, EffectState, ExecutionBudget, GrantTarget, Home, ManualClock, RamDisk,
    RamMedia, RawBytes, ReclaimLimits, Run, MAIN,
};
use worth_store::Media;
use worth_value::{decode_admitted, encode_column, DecodeBudget};

pub(super) fn attach(
    w: &World,
    branch: BranchId,
    existing: Option<EntityRef<Artifact>>,
    bytes: &[u8],
) -> Test<EntityRef<Artifact>> {
    let session = w.home.session(w.people.ana)?;
    session.branches().switch(branch)?;
    let mut writer = session.blobs().writer()?;
    writer.push(bytes)?;
    let ticket = writer.commit()?;
    Ok(session
        .act::<Edit, _>(Run::Fresh, w.people.ana, None, |d| {
            let id = match existing {
                Some(id) => id,
                None => d.in_scope(SCOPE).insert(Artifact { data: None })?,
            };
            d.attach_blob(id, Artifact::DATA, ticket)?;
            Ok(id)
        })?
        .executed()?
        .0)
}

/// Ana's question of kind `J` about a quote with files `rows`, on `branch`.
pub(super) fn request<J: Asks>(
    w: &World,
    branch: BranchId,
    rows: &[EntityRef<Artifact>],
    authority: JobAuthority,
    attempts: u32,
) -> Test<JobId> {
    let session = w.home.session(w.people.ana)?;
    session.branches().switch(branch)?;
    let quote = Quote {
        first: rows.first().copied(),
        second: rows.get(1).copied(),
        ..Quote::of(1)
    };
    let options = JobOptions {
        authority,
        timeout: LEASE,
        max_attempts: attempts,
    };
    Ok(J::ask(&w.jobs, &session, quoted(&session, quote)?, options)?.1)
}

/// Whether `asked` was refused as one the job's worker may not be told.
fn refused(asked: Test<JobId>) -> bool {
    asked.is_err_and(|error| matches!(error.downcast_ref::<Error>(), Some(Error::LeaseRefused)))
}

pub(super) fn issue(w: &World) -> Test<LeasedJob<Render>> {
    let (mut worker, rx) = w.worker()?;
    worker.drain_due()?;
    Ok(rx.try_recv()?)
}

fn remote(
    server: &WorthHttpServer<Desk>,
    lease: &SignedJobLease,
    input: JobInput,
    offset: u64,
    length: u64,
) -> Test<(u16, Vec<u8>)> {
    let body = encode_column(&JobDownload {
        lease: RawBytes::try_new(lease.as_bytes().to_vec())?,
        input,
        offset,
        length,
    })?;
    post(server, DOWNLOAD_PATH, body.as_bytes())
}

fn first(leased: &LeasedJob<Render>) -> Test<JobInput> {
    Ok(*leased.blobs.first().ok_or("missing input")?)
}

#[test]
fn job_id_is_exactly_one_fixed_width_digest() -> Test {
    let bytes = *b"0123456789abcdef0123456789ABCDEF";
    let job = JobId::from_bytes(bytes);
    assert_eq!(job.to_bytes(), bytes);
    let mut column = encode_column(&job)?.into_vec();
    assert_eq!(column.get(8..), Some(bytes.as_slice()));
    assert_eq!(
        decode_admitted::<JobId>(&column, DecodeBudget::STORED)?,
        job
    );
    column.push(0);
    assert!(matches!(
        decode_admitted::<JobId>(&column, DecodeBudget::STORED),
        Err(worth_value::Error::TrailingBytes { extra: 1 })
    ));
    column.truncate(8 + 31);
    assert!(matches!(
        decode_admitted::<JobId>(&column, DecodeBudget::STORED),
        Err(worth_value::Error::Truncated { .. })
    ));
    Ok(())
}

#[test]
fn persisted_input_jobs_can_be_watched_and_cancelled_after_cold_reopen() -> Test {
    let s = Staging::new()?;
    let w = &s.w;
    let row = attach(w, MAIN, None, b"solver input")?;
    let direct = request::<Render>(w, MAIN, &[row], w.workload(), 3)?.to_bytes();
    let staged = encode_column(&request::<Import>(
        w,
        MAIN,
        &[row],
        JobAuthority::Workload(s.importer),
        3,
    )?)?;

    let w = s.reopen()?.w;
    let watcher = w.home.session(w.people.ana)?;
    let jobs = [
        JobId::from_bytes(direct),
        decode_admitted::<JobId>(staged.as_bytes(), DecodeBudget::STORED)?,
    ];
    for job in jobs {
        assert_eq!(
            w.jobs.status(&w.home.session(w.people.ana)?, job)?,
            JobStatus::Pending
        );
        let mut watch = w.jobs.watch(job, &watcher, || {})?;
        assert!(!watch.changed()?);
        let cancelled = JobStatus::Cancelled { attempt: 0 };
        assert_eq!(w.jobs.cancel(w.people.ana, job)?, cancelled);
        assert!(watch.changed()?);
        assert_eq!(
            w.jobs.status(&w.home.session(w.people.ana)?, job)?,
            cancelled
        );
    }
    Ok(())
}

#[test]
fn unknown_ids_and_foreign_requests_are_refused_without_a_watch() -> Test {
    let w = World::new()?;
    let missing = JobId::from_bytes([0xa5; 32]);
    let owner = w.home.session(w.people.ana)?;
    assert!(matches!(
        w.jobs.status(&w.home.session(w.people.ana)?, missing),
        Err(Error::UnknownJob)
    ));
    assert!(matches!(
        w.jobs.watch(missing, &owner, || {}),
        Err(Error::UnknownJob)
    ));
    assert!(matches!(
        w.jobs.cancel(w.people.ana, missing),
        Err(Error::UnknownJob)
    ));

    let known = w.request(1, w.workload())?;
    let other = w.home.session(w.people.reader)?;
    for job in [missing, JobId::from_bytes(known.to_bytes())] {
        assert!(matches!(
            w.jobs.watch(job, &other, || {}),
            Err(Error::UnknownJob)
        ));
        assert!(matches!(
            w.jobs.cancel(w.people.reader, job),
            Err(Error::UnknownJob)
        ));
    }
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, known)?,
        JobStatus::Pending
    );
    Ok(())
}

#[test]
fn replacement_retires_old_ranges_and_reasking_mints_a_new_job() -> Test {
    let w = World::new()?;
    let data: Vec<u8> = (0..=250).cycle().take(90_000).collect();
    let id = attach(&w, MAIN, None, &data)?;
    let a = request::<Render>(&w, MAIN, &[id], w.workload(), 3)?;
    let leased = issue(&w)?;
    let input = first(&leased)?;
    let token = w.jobs.verify(&leased.lease)?;
    let (mut got, ledger) = w.jobs.download::<Render>(&token, input, 0, 65_537)?;
    assert_eq!(ledger.charged_bytes().get(), 65_537);
    let server = server(&w)?;
    let (status, tail) = remote(&server, &leased.lease, input, 65_537, 65_537)?;
    assert_eq!(status, 200);
    got.extend(tail);
    assert_eq!(got, data);
    assert_eq!(
        remote(&server, &leased.lease, input, 0, MAX_DOWNLOAD_BYTES + 1)?,
        (413, vec![])
    );
    assert!(matches!(
        w.jobs.download::<Render>(&token, input, u64::MAX, 1),
        Err(Error::BodyTooLarge)
    ));
    attach(&w, MAIN, Some(id), b"replacement")?;
    let b = request::<Render>(&w, MAIN, &[id], w.workload(), 3)?;
    assert_ne!(a, b);
    let other = issue(&w)?;
    assert_eq!(remote(&server, &leased.lease, input, 0, 32)?, (409, vec![]));
    assert_eq!(
        remote(&server, &other.lease, first(&other)?, 0, 32)?,
        (200, b"replacement".to_vec())
    );
    attach(&w, MAIN, Some(id), &data)?;
    let again = request::<Render>(&w, MAIN, &[id], w.workload(), 3)?;
    assert_ne!(a, again);
    assert!(matches!(
        w.jobs.download::<Render>(&token, input, 0, 1),
        Err(Error::JobEnded)
    ));
    Ok(())
}

fn directory_retry(path: &Path) -> Test {
    let clock = std::sync::Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    let config = config(HOME, &clock);
    let created = Home::<Desk>::directory(path, DirectoryMode::CreateOnly, config.clone());
    let w = World::opened(clock, RamDisk::new(), created)?;
    let id = attach(&w, MAIN, None, b"original")?;
    let job = request::<Render>(&w, MAIN, &[id], w.workload(), 3)?;
    let leased = issue(&w)?;
    let token = w.jobs.verify(&leased.lease)?;
    let input = first(&leased)?;
    attach(&w, MAIN, None, b"unrelated")?;
    assert_eq!(
        w.jobs.download::<Render>(&token, input, 0, 8)?.0,
        b"original"
    );
    w.home.checkpoint()?;
    w.home.close()?;
    let w = w.reopened(|_, home| {
        drop(home);
        let existing = DirectoryMode::ExistingOnly;
        Ok(Home::<Desk>::directory(path, existing, config))
    })?;
    assert!(matches!(
        w.jobs.download::<Render>(&token, input, 0, 8),
        Err(Error::LeaseRefused)
    ));
    assert_eq!(
        remote(&server(&w)?, &leased.lease, input, 0, 8)?,
        (401, vec![])
    );
    let (mut worker, rx) = w.worker()?;
    w.pump_to_retry(&mut worker, job, LEASE + Duration::from_secs(62))?;
    let next = rx.try_recv()?;
    assert_eq!(first(&next)?, input);
    let current = w.jobs.verify(&next.lease)?;
    assert_eq!(current.attempt(), 2);
    assert_eq!(
        w.jobs.download::<Render>(&current, input, 0, 8)?.0,
        b"original"
    );
    Ok(())
}

/// A desk whose operator allows one job request `units` of work.
pub(super) fn bounded_world(units: u64) -> Test<World> {
    let budget = ExecutionBudget::bounded(
        NonZeroU64::new(units).ok_or("units")?,
        NonZeroU64::new(4).ok_or("bytes")?,
    );
    World::with(worth_store::FaultPlan::none(), |config| {
        config.max_job_budget(budget)
    })
}

const UNITS: u64 = 256;

const OVER_BUDGET: worth_query_host::Stop =
    worth_query_host::Stop::Execution(worth_query_host::ExecutionStop::BudgetExceeded);

#[derive(worth_query_decl::WorthEntity)]
#[worth(name = "desk.restricted")]
pub struct Restricted {
    pub label: u64,
    #[worth(sensitive)]
    pub data: Option<worth_query_decl::BlobField<Sheet>>,
}

mod custody_recovery;

mod hidden_inputs;
