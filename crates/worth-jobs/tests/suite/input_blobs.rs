//! Ask, publish, recover and download through the same public doors as a worker.
use super::http::server;
use super::staging_world::{feature, Import, Staging};
use super::worker_control::{post, Artifact};
use super::world::{
    config, quoted, Asks, Desk, Quote, Render, Sheet, Test, World, HOME, LEASE, SCOPE,
};
use std::{fs, num::NonZeroU64, path::Path, time::Duration};
use worth_http::WorthHttpServer;
use worth_jobs::{
    Error, Heartbeat, JobAuthority, JobDownload, JobHost, JobId, JobInput, JobOptions, JobStatus,
    LeasedJob, SignedJobLease, WorthJob, DOWNLOAD_PATH, MAX_DOWNLOAD_BYTES,
};
use worth_query_decl::{EntityRef, Timestamp};
use worth_query_host::{BranchId, ExecutionBudget, GrantTarget, RawBytes, MAIN};
use worth_query_open::{DirectoryMode, ManualClock, RamDisk, RamMedia};
use worth_query_ops::EffectState;
use worth_query_ops::ReclaimLimits;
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
    let mut writer = session.upload_blob()?;
    writer.push(bytes)?;
    let ticket = writer.commit()?;
    Ok(session.act(super::world::AttachArtifact {
        existing,
        staged_bytes: super::world::encode_staged(&ticket)?,
    })?)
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
        deadline: None,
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
fn job_id_is_one_fixed_width_digest_in_a_versioned_key_frame() -> Test {
    let bytes = *b"0123456789abcdef0123456789ABCDEF";
    let job = JobId::from_bytes(bytes);
    assert_eq!(job.to_bytes(), bytes);
    let mut column = encode_column(&job)?.into_vec();
    let mut expected = vec![1];
    expected.extend(17_u32.to_le_bytes());
    expected.extend(b"worth.jobs.job_id");
    expected.extend(1_u16.to_le_bytes());
    let field = encode_column(&bytes)?;
    expected.extend(u32::try_from(field.as_bytes().len())?.to_le_bytes());
    expected.extend(field.as_bytes());
    assert_eq!(column.get(8..), Some(expected.as_slice()));
    assert_eq!(
        decode_admitted::<JobId>(&column, DecodeBudget::STORED)?,
        job
    );
    column.push(0);
    assert!(matches!(
        decode_admitted::<JobId>(&column, DecodeBudget::STORED),
        Err(worth_value::Error::TrailingBytes { extra: 1 })
    ));
    // Every proper prefix, including a truncated inner column, must fail.
    for end in 0..8 + expected.len() {
        assert!(
            decode_admitted::<JobId>(
                column.get(..end).ok_or("prefix outside column")?,
                DecodeBudget::STORED
            )
            .is_err(),
            "accepted {end} bytes"
        );
    }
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

#[test]
fn hidden_missing_undeclared_and_foreign_slots_have_one_refusal() -> Test {
    let w = World::new()?;
    let id = attach(&w, MAIN, None, b"private object")?;
    let second = attach(&w, MAIN, None, b"other object")?;
    request::<Render>(&w, MAIN, &[id, second], w.workload(), 3)?;
    let leased = issue(&w)?;
    request::<Render>(&w, MAIN, &[second], w.workload(), 3)?;
    let other = issue(&w)?;
    let input = first(&leased)?;
    let server = server(&w)?;
    let token = w.jobs.verify(&leased.lease)?;
    let read = |slot| remote(&server, &leased.lease, slot, 0, 32);
    assert_eq!(read(input)?, (200, b"private object".to_vec()));
    assert_eq!(
        read(*leased.blobs.get(1).ok_or("second slot")?)?,
        (200, b"other object".to_vec())
    );
    let refused = (401, Vec::new());
    for slot in [
        first(&other)?,
        JobInput { index: 2, ..input },
        JobInput {
            index: u64::MAX,
            ..input
        },
    ] {
        assert_eq!(read(slot)?, refused);
        assert!(matches!(
            w.jobs.download::<Render>(&token, slot, 0, 32),
            Err(Error::LeaseRefused)
        ));
    }
    w.home
        .session(w.people.ana)?
        .act(super::world::ClearArtifact { artifact: second })?;
    // The question named both files, so losing one retires all of it.
    let cleared = *leased.blobs.get(1).ok_or("second slot")?;
    let refused = (409, Vec::new());
    assert_eq!(read(cleared)?, refused);
    assert_eq!(read(input)?, refused);
    w.home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(SCOPE),
            worth_query_host::grant_named(b"robot"),
        )
    })?;
    assert_eq!(read(cleared)?, refused);
    assert_eq!(read(input)?, refused);
    assert!(matches!(
        w.jobs.download::<Render>(&token, input, 0, 32),
        Err(Error::JobEnded)
    ));
    assert!(self::refused(request::<Render>(
        &w,
        MAIN,
        &[id],
        w.workload(),
        3
    )));
    Ok(())
}

#[test]
fn renewed_cancelled_expired_revoked_and_foreign_leases_fence_both_doors() -> Test {
    for case in ["renew", "cancel", "expire", "revoke", "foreign"] {
        let w = World::new()?;
        let id = attach(&w, MAIN, None, b"live")?;
        let job = request::<Render>(&w, MAIN, &[id], w.delegated(), 3)?;
        let leased = issue(&w)?;
        let input = first(&leased)?;
        let token = w.jobs.verify(&leased.lease)?;
        let mut other;
        let home = if case == "foreign" {
            other = World::new()?;
            let (fork, _) = worth_query_ops::OpsHome::new(&w.home).environment_fork(
                RamMedia::new(&worth_query_open::RamDisk::new()),
                config(worth_query_host::HomeId::from_bytes([43; 16]), &w.clock),
            )?;
            other.jobs = JobHost::open(fork.clone(), w.custody.signer()?)?;
            other.home = fork;
            &other
        } else {
            &w
        };
        let server = server(home)?;
        assert_eq!(w.jobs.download::<Render>(&token, input, 0, 4)?.0, b"live");
        match case {
            "renew" => {
                w.advance(Duration::from_secs(1))?;
                assert!(matches!(
                    w.jobs.heartbeat(&token, None)?,
                    Heartbeat::Renewed(_)
                ));
            }
            "cancel" => {
                w.jobs.cancel(w.people.ana, job)?;
            }
            "expire" => w.advance(LEASE)?,
            "revoke" => {
                w.home.govern(|tx| {
                    tx.revoke(
                        GrantTarget::Scope(SCOPE),
                        worth_query_host::grant_named(b"bot<-ana"),
                    )
                })?;
            }
            "foreign" => (),
            _ => return Err("unknown case".into()),
        }
        let result = home.jobs.download::<Render>(&token, input, 0, 4);
        let status = match (case, result) {
            ("renew", Err(Error::StaleAttempt))
            | ("cancel", Err(Error::JobEnded))
            | ("expire", Err(Error::LeaseExpired)) => 409,
            ("revoke", Err(Error::JobEnded)) => 409,
            ("foreign", Err(Error::LeaseRefused)) => 401,
            (_, result) => return Err(format!("{case} unexpected download {result:?}").into()),
        };
        assert_eq!(
            remote(&server, &leased.lease, input, 0, 4)?,
            (status, vec![]),
            "{case}"
        );
    }
    Ok(())
}

mod storage;
pub(super) mod witnessed;
pub use storage::Restricted;
