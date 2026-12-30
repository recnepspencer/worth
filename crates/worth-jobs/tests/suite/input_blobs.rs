//! Enqueue, publish, recover and download through the same public doors as a worker.
use super::http::server;
use super::staging_world::{feature, Import, Staging};
use super::worker_control::{post, Artifact};
use super::world::{
    config, enroll, Attach, Desk, Render, RenderInput, Request, Test, World, HOME, LEASE, SCOPE,
};
use std::{fs, num::NonZeroU64, path::Path, time::Duration};
use worth_http::WorthHttpServer;
use worth_jobs::{
    enqueue_with_inputs, Error, Heartbeat, JobAuthority, JobDispatch, JobDownload, JobHost, JobId,
    JobInput, JobOptions, JobStatus, LeasedJob, SignedJobLease, WorthJob, DOWNLOAD_PATH,
};
use worth_query_decl::{Declares, Effect, EntityRef};
use worth_query_host::{
    BranchId, DirectoryMode, EffectField, EffectState, ExecutionBudget, GrantTarget, Home,
    InlineBytes, RamMedia, ReclaimLimits, Run, MAIN,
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
        .act::<Attach, _>(Run::Fresh, w.people.ana, None, |d| {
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

pub(super) fn request<J: WorthJob<Input = RenderInput>>(
    w: &World,
    branch: BranchId,
    rows: &[EntityRef<Artifact>],
    authority: JobAuthority,
    attempts: u32,
) -> Result<JobId, Error>
where
    Desk: Declares<Effect, JobDispatch<J>>,
{
    let session = w.home.session(w.people.ana)?;
    session.branches().switch(branch)?;
    let fields: Vec<_> = rows
        .iter()
        .map(|&id| EffectField::new(id, Artifact::DATA))
        .collect();
    let options = JobOptions {
        authority,
        timeout: LEASE,
        max_attempts: attempts,
    };
    Ok(session
        .try_act::<Request, _, Error>(Run::Fresh, w.people.ana, None, |d| {
            enqueue_with_inputs::<J>(
                d,
                &RenderInput {
                    quote: 1,
                    template: 1,
                },
                options,
                &fields,
            )
        })?
        .executed()?
        .0)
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
        lease: InlineBytes::try_new(lease.as_bytes().to_vec())?,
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
    assert_eq!(
        (ledger.work_units(), ledger.charged_bytes().get()),
        (2, 65_537)
    );
    let server = server(&w)?;
    let (status, tail) = remote(&server, &leased.lease, input, 65_537, 65_537)?;
    assert_eq!(status, 200);
    got.extend(tail);
    assert_eq!(got, data);
    assert_eq!(
        remote(&server, &leased.lease, input, 0, 65_538)?,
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
        .act::<Attach, _>(Run::Fresh, w.people.ana, None, |d| {
            d.set(second, Artifact::DATA, None)
        })?
        .executed()?;
    let cleared = *leased.blobs.get(1).ok_or("second slot")?;
    let refused = (409, Vec::new());
    assert_eq!(read(cleared)?, refused);
    let g = w.home.governance();
    g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"robot"))?;
    assert_eq!(read(cleared)?, refused);
    assert_eq!(read(input)?, refused);
    assert!(matches!(
        w.jobs.download::<Render>(&token, input, 0, 32),
        Err(Error::JobEnded)
    ));
    assert!(matches!(
        request::<Render>(&w, MAIN, &[id], w.workload(), 3),
        Err(Error::LeaseRefused)
    ));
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
            let (fork, _) = w.home.environment_fork(
                RamMedia::new(&worth_query_host::RamDisk::new()),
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
                let g = w.home.governance();
                g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"bot<-ana"))?;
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

#[test]
fn count_individual_and_total_limits_refuse_before_dispatch() -> Test {
    let w = World::new()?;
    let a = attach(&w, MAIN, None, &vec![2; 70_000])?;
    let b = attach(&w, MAIN, None, &vec![3; 70_000])?;
    let big = attach(&w, MAIN, None, &vec![4; 100_001])?;
    let tiny = attach(&w, MAIN, None, b"small")?;
    for fields in [vec![tiny, tiny, tiny], vec![a, b], vec![big]] {
        assert!(matches!(
            request::<Render>(&w, MAIN, &fields, w.workload(), 3),
            Err(Error::BodyTooLarge)
        ));
    }
    assert!(w.home.effects().due_effects(10)?.is_empty());
    Ok(())
}

#[test]
fn feature_inputs_survive_staged_admission_without_reading_main() -> Test {
    let s = Staging::new()?;
    let branch = feature(&s)?;
    let w = &s.w;
    let id = attach(w, branch, None, b"feature")?;
    let job = request::<Import>(w, branch, &[id], JobAuthority::Workload(s.importer), 3)?;
    let (mut worker, rx) = s.worker::<Import>()?;
    worker.drain_due()?;
    let signed = rx.try_recv()?;
    let token = w.jobs.verify(&signed)?;
    let input = JobInput {
        job: job.to_bytes(),
        index: 0,
    };
    assert_eq!(
        w.jobs.download::<Import>(&token, input, 0, 7)?.0,
        b"feature"
    );
    assert!(s.complete::<Import>(&signed, 4)?.intake.is_some());
    assert!(w.jobs.download::<Import>(&token, input, 0, 7).is_err());
    Ok(())
}

#[test]
fn directory_reopen_reissues_the_original_bytes_and_fences_the_old_epoch() -> Test {
    let parent =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("input-reopen-{}", std::process::id()));
    fs::create_dir(&parent)?;
    let result = directory_retry(&parent.join("home"));
    fs::remove_dir_all(parent)?;
    result
}

fn directory_retry(path: &Path) -> Test {
    let mut w = World::new()?;
    let (home, _) =
        Home::<Desk>::directory(path, DirectoryMode::CreateOnly, config(HOME, &w.clock)).open()?;
    w.people = enroll(&home)?;
    w.jobs = JobHost::open(home.clone(), w.custody.signer()?)?;
    w.home = home;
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
    let World {
        clock,
        disk,
        custody,
        people,
        home,
        jobs,
    } = w;
    drop((home, jobs));
    let (home, _) =
        Home::<Desk>::directory(path, DirectoryMode::ExistingOnly, config(HOME, &clock)).open()?;
    let jobs = JobHost::open(home.clone(), custody.signer()?)?;
    let w = World {
        clock,
        disk,
        custody,
        people,
        home,
        jobs,
    };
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

#[test]
fn a_missing_storage_segment_is_an_outage_when_opening_a_declared_input() -> Test {
    let w = World::new()?;
    let id = attach(&w, MAIN, None, b"input")?;
    request::<Render>(&w, MAIN, &[id], w.workload(), 3)?;
    let leased = issue(&w)?;
    let input = first(&leased)?;
    let token = w.jobs.verify(&leased.lease)?;
    let media = RamMedia::new(&w.disk);
    for file in media.list("blobs/segments")? {
        media.remove(&format!("blobs/segments/{file}"))?;
    }
    assert!(matches!(
        w.jobs.download::<Render>(&token, input, 0, 5),
        Err(Error::Home(worth_query_host::Error::Store(_)))
    ));
    assert_eq!(
        remote(&server(&w)?, &leased.lease, input, 0, 5)?,
        (503, vec![])
    );
    Ok(())
}

#[test]
fn corrupt_storage_never_returns_a_partial_range() -> Test {
    let w = World::new()?;
    let data = b"uniquely identifiable input bytes";
    let id = attach(&w, MAIN, None, data)?;
    request::<Render>(&w, MAIN, &[id], w.workload(), 3)?;
    let leased = issue(&w)?;
    let input = first(&leased)?;
    let token = w.jobs.verify(&leased.lease)?;
    let mut changed = false;
    for file in RamMedia::new(&w.disk).list("blobs/segments")? {
        let path = format!("blobs/segments/{file}");
        let bytes = w.disk.contents(&path).ok_or("missing segment")?;
        if let Some(index) = bytes.windows(data.len()).position(|chunk| chunk == data) {
            changed = w.disk.corrupt(&path, index, b"X");
            break;
        }
    }
    assert!(changed);
    assert!(matches!(
        w.jobs.download::<Render>(&token, input, 1, 8),
        Err(Error::Home(_))
    ));
    let (status, body) = remote(&server(&w)?, &leased.lease, input, 1, 8)?;
    assert_eq!((status, body), (503, vec![]));
    Ok(())
}

pub(super) fn bounded_world() -> Test<World> {
    let mut w = World::new()?;
    let budget = ExecutionBudget::bounded(
        NonZeroU64::new(16).ok_or("units")?,
        NonZeroU64::new(4).ok_or("bytes")?,
    );
    let disk = worth_query_host::RamDisk::new();
    let (home, _) = Home::<Desk>::open(
        RamMedia::new(&disk),
        config(HOME, &w.clock).max_job_budget(budget),
    )?;
    w.people = enroll(&home)?;
    w.jobs = JobHost::open(home.clone(), w.custody.signer()?)?;
    w.home = home;
    w.disk = disk;
    Ok(w)
}

const OVER_BUDGET: worth_query_host::Stop =
    worth_query_host::Stop::Execution(worth_query_host::ExecutionStop::BudgetExceeded);

#[test]
fn the_operator_budget_refuses_oversized_reads_and_stops_structural_admission() -> Test {
    let w = bounded_world()?;
    let id = attach(&w, MAIN, None, b"five!")?;
    request::<Render>(&w, MAIN, &[id], w.workload(), 3)?;
    let leased = issue(&w)?;
    let input = first(&leased)?;
    let token = w.jobs.verify(&leased.lease)?;
    assert_eq!(w.jobs.download::<Render>(&token, input, 0, 4)?.0, b"five");
    assert!(
        matches!(w.jobs.download::<Render>(&token,input,0,5),Err(Error::Home(error)) if error.interruption() == Some(OVER_BUDGET))
    );
    let result = w.jobs.complete_job::<Render>(
        token,
        &super::world::RenderOutput { pages: 17 },
        |_, _, _| Err(Error::Corrupt),
    );
    assert!(matches!(result, Err(Error::Home(error)) if error.interruption() == Some(OVER_BUDGET)));
    assert_eq!(w.renderings()?, 0);
    Ok(())
}

#[test]
fn deleting_the_origin_keeps_the_input_until_dispatch_cancellation() -> Test {
    let s = Staging::new()?;
    let w = &s.w;
    let branch = feature(&s)?;
    let id = attach(w, branch, None, b"original")?;
    request::<Render>(w, branch, &[id], w.workload(), 3)?;
    let leased = issue(w)?;
    let input = first(&leased)?;
    let token = w.jobs.verify(&leased.lease)?;
    attach(w, branch, Some(id), b"replacement")?;
    let download = || w.jobs.download::<Render>(&token, input, 0, 8);
    assert!(matches!(download(), Err(Error::JobEnded)));

    // Deletion withdraws authority immediately. Only the live dispatch
    // still roots the original until cancellation.
    s.session(w.people.ana)?.branches().delete("feature")?;
    let sweep = || {
        w.home
            .storage()
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)
    };
    let replacement = sweep()?;
    assert_eq!(replacement.chunks_removed, 1);
    let scrub = w.home.storage().scrub_step(2)?;
    assert_eq!(scrub.chunks_checked, 1);
    assert!(scrub.completed_pass && scrub.corrupt_chunks.is_empty());
    assert!(matches!(download(), Err(Error::JobEnded)));

    // Stop at cancellation, before periodic maintenance can sweep the input.
    let (mut worker, _) = w.worker()?;
    assert!(
        w.pump_until(&mut worker, LEASE + Duration::from_secs(62), || {
            w.home
                .effects()
                .effect(token.effect())
                .is_ok_and(|record| record.state() == EffectState::Cancelled)
        })?
    );
    let original = sweep()?;
    assert_eq!(original.chunks_removed, 1);
    assert!(replacement.bytes_removed > original.bytes_removed);
    Ok(())
}

#[test]
fn only_live_dispatches_hold_inputs_after_the_last_history_reference_is_gone() -> Test {
    for end in ["complete", "cancel", "refuse", "dead"] {
        let s = Staging::new()?;
        let w = &s.w;
        let branch = feature(&s)?;
        let id = attach(w, branch, None, b"original")?;
        let job = request::<Render>(w, branch, &[id], w.workload(), 1)?;
        let leased = issue(w)?;
        let input = first(&leased)?;
        let token = w.jobs.verify(&leased.lease)?;
        let effect = token.effect();
        let before = w.home.effects().effect(effect)?;
        assert!(before.retained_input(0).is_some());
        attach(w, branch, None, b"unrelated")?;
        let sweep = || {
            w.home
                .storage()
                .reclaim_within_budget(ReclaimLimits::UNBOUNDED)
        };
        assert_eq!(sweep()?.chunks_removed, 0);
        assert_eq!(
            w.jobs.download::<Render>(&token, input, 0, 8)?.0,
            b"original"
        );
        match end {
            "complete" => {
                s.complete::<Render>(&leased.lease, 3)?;
            }
            "cancel" => {
                w.jobs.cancel(w.people.ana, job)?;
                w.jobs.acknowledge_cancel(&token)?;
            }
            "refuse" => {
                w.home.governance().deactivate_principal(w.people.robot)?;
                assert!(matches!(
                    s.complete::<Render>(&leased.lease, 3),
                    Err(Error::JobEnded)
                ));
            }
            "dead" => {
                let (mut worker, _) = w.worker()?;
                w.pump(&mut worker, LEASE + Duration::from_secs(62))?;
                assert!(matches!(
                    w.jobs.status(&w.home.session(w.people.ana)?, job)?,
                    JobStatus::DeadLettered { .. }
                ));
            }
            _ => return Err("unknown ending".into()),
        }
        let after = w.home.effects().effect(effect)?;
        assert_eq!(before.intent(), after.intent());
        assert!(after.retained_input(0).is_none(), "{end}");
        // History itself owns the old object until the feature is retired.
        s.session(w.people.ana)?.branches().delete("feature")?;
        assert_eq!(sweep()?.chunks_removed, 2, "{end}");
    }
    Ok(())
}

#[test]
fn only_the_declared_purpose_can_capture_a_field_and_replay_it_from_the_journal() -> Test {
    let w = World::new()?;
    let id = attach(&w, MAIN, None, b"journal input")?;
    super::purposed_agents::bind(&w, Some(worth_query_host::PurposeId::new(99)), None)?;
    assert!(matches!(
        request::<Render>(&w, MAIN, &[id], w.workload(), 3),
        Err(Error::LeaseRefused)
    ));
    super::purposed_agents::bind(&w, Some(Render::PURPOSE), None)?;
    request::<Render>(&w, MAIN, &[id], w.workload(), 3)?;
    attach(&w, MAIN, None, b"unrelated")?;
    let w = w.crash_and_reopen()?;
    let leased = issue(&w)?;
    let input = first(&leased)?;
    let token = w.jobs.verify(&leased.lease)?;
    assert_eq!(
        w.jobs.download::<Render>(&token, input, 0, 20)?.0,
        b"journal input"
    );
    Ok(())
}

#[derive(worth_query_decl::WorthSchema)]
#[worth(entity = "desk.restricted")]
pub struct Restricted {
    pub label: u64,
    #[worth(sensitive)]
    pub data: Option<worth_query_decl::BlobField<super::world::RenderOutput>>,
}

#[test]
fn losing_only_sensitive_field_access_hides_the_next_range_even_on_a_visible_row() -> Test {
    use worth_query_host::{Ability, Grant, Rights};
    let w = World::new()?;
    let g = w.home.governance();
    let scope = GrantTarget::Scope(SCOPE);
    let rights = Rights::of(&[Ability::ReadSensitive, Ability::Reveal]);
    g.grant(&Grant::allow(
        g.grant_id(b"author-sensitive"),
        w.people.ana,
        rights,
        scope,
    ))?;
    let ana = w.home.session(w.people.ana)?;
    let mut writer = ana.blobs().writer()?;
    writer.push(b"secret")?;
    let ticket = writer.commit()?;
    let id = ana
        .act::<Attach, _>(Run::Fresh, w.people.ana, None, |d| {
            let id = d.in_scope(SCOPE).insert(Restricted {
                label: 23,
                data: None,
            })?;
            d.attach_blob(id, Restricted::DATA, ticket)?;
            Ok(id)
        })?
        .executed()?
        .0;
    let enqueue = || -> Result<JobId, Error> {
        Ok(ana
            .try_act::<Request, _, Error>(Run::Fresh, w.people.ana, None, |d| {
                enqueue_with_inputs::<Render>(
                    d,
                    &RenderInput {
                        quote: 7,
                        template: 1,
                    },
                    JobOptions {
                        authority: w.workload(),
                        timeout: LEASE,
                        max_attempts: 1,
                    },
                    &[EffectField::new(id, Restricted::DATA)],
                )
            })?
            .executed()?
            .0)
    };
    assert!(matches!(enqueue(), Err(Error::LeaseRefused)));
    let grant = g.grant_id(b"worker-sensitive");
    g.grant(&Grant::allow(grant, w.people.robot, rights, scope).for_purpose(Render::PURPOSE))?;
    enqueue()?;
    let leased = issue(&w)?;
    let input = first(&leased)?;
    let token = w.jobs.verify(&leased.lease)?;
    let server = server(&w)?;
    assert_eq!(
        remote(&server, &leased.lease, input, 0, 3)?,
        (200, b"sec".to_vec())
    );
    g.revoke(scope, grant)?;
    let robot = w
        .home
        .session(w.people.robot)?
        .with_purpose(Some(Render::PURPOSE));
    assert_eq!(robot.pin()?.view(id)?.label, 23);
    assert_eq!(remote(&server, &leased.lease, input, 3, 3)?, (409, vec![]));
    assert!(matches!(
        w.jobs.download::<Render>(&token, input, 3, 3),
        Err(Error::JobEnded)
    ));
    Ok(())
}
