//! What a worker may do besides answering: renew its lease, report how far
//! it got, upload parts, and stop when it is asked to.
use super::http::{exchange, Nobody};
use super::output_families::{solved, Body, Field, Tile};
use super::staging_world::Staging;
use super::world::{
    Briefing, Desk, Quote, Render, Sheet, Test, World, LEASE, RENDER_PURPOSE, SCOPE,
};
use std::time::Duration;
use worth_http::{HttpLimits, WorthHttpRouter, WorthHttpServer};
use worth_jobs::{
    AdmissionMode, Error, FamilyLimits, Heartbeat, JobBlob, JobCompletion, JobHeartbeat, JobLimits,
    JobOptions, JobProgress, JobStatus, Parts, ReadPin, SignedJobLease, WorthJob, COMPLETE_PATH,
    HEARTBEAT_PATH, MAX_COMPLETION_BODY_BYTES, UPLOAD_PATH,
};
use worth_query_decl::{BlobField, EntityRef, EvidenceRef, PurposeId, WorthEntity};
use worth_query_host::{RawBytes, ReclaimLimits};
use worth_value::{decode_admitted, encode_column, DecodeBudget};

/// A file a quote names.
#[derive(WorthEntity)]
#[worth(name = "desk.artifact")]
pub struct Artifact {
    pub data: Option<BlobField<Sheet>>,
}

/// A kind bounded tightly enough to meet each of its limits in a test.
pub struct Export;
impl WorthJob for Export {
    const DESTINATION: u64 = Render::DESTINATION;
    const OPERATION: u64 = 81;
    const PURPOSE: PurposeId = RENDER_PURPOSE;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const LIMITS: JobLimits = JobLimits {
        max_completion_bytes: 128,
        max_staged_blobs: 256,
        max_staged_bytes: 4 << 20,
        max_upload_bytes: 4 << 20,
        max_runtime: Duration::from_secs(90),
        family: Some(FamilyLimits {
            max_parts: 256,
            max_part_bytes: 4 << 20,
            max_bytes: 4 << 20,
        }),
        ..JobLimits::DEFAULT
    };
    type Answer = Field;
}

/// A scan of a quote, returned whole in the completion.
#[derive(WorthEntity)]
#[worth(name = "desk.scan", answers = Briefing)]
pub struct Scan {
    pub quote: EntityRef<Quote>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Briefing>,
    #[worth(answer = job)]
    pub image: Option<RawBytes>,
}

/// A pack of one part at `key` that takes `bytes` on the wire.
pub(super) fn pack_of(key: u64, fill: u8, bytes: usize) -> Test<Vec<u8>> {
    let framing = worth_jobs::pack_v1(&[(key, &[fill])])?.len() - 1;
    let body = vec![fill; bytes.checked_sub(framing).ok_or("a pack has a directory")?];
    let pack = worth_jobs::pack_v1(&[(key, &body)])?;
    assert_eq!(pack.len(), bytes);
    Ok(pack)
}

/// The least a pack takes on the wire: its directory and one byte.
pub(super) const SMALLEST: usize = 65;

pub(super) fn post(
    server: &WorthHttpServer<Desk>,
    path: &str,
    body: &[u8],
) -> Test<(u16, Vec<u8>)> {
    let mut bytes=format!("POST {path} HTTP/1.1\r\nHost: jobs.example.com\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n",body.len()).into_bytes();
    bytes.extend_from_slice(body);
    exchange(server, &bytes)
}

#[test]
fn remote_parts_spend_only_their_attempts_ticket_and_survive_reopen() -> Test {
    let s = Staging::new()?;
    let w = &s.w;
    let one_tile = |number| Quote {
        wanted: vec![1].into(),
        ..Quote::of(number)
    };
    let leases = s.attempted::<Export>([one_tile(1), one_tile(2)], w.workload(), 3)?;
    let [one, two] = leases.as_slice() else {
        return Err("two leases".into());
    };
    let mut router = WorthHttpRouter::new();
    w.jobs
        .completions()
        .family::<Export>()?
        .mount(&mut router)?;
    let server = WorthHttpServer::new(
        w.home.clone(),
        router,
        Nobody,
        HttpLimits {
            max_body_bytes: 5 << 20,
            ..Default::default()
        },
    )?;
    let bytes: Vec<u8> = (0..=250).cycle().take((4 << 20) - 128).collect();
    let tile = Body::new(bytes)?;
    let data = Parts::<Field>::pack(&[(1, tile.clone())])?;
    let mut body = u16::try_from(one.as_bytes().len())?.to_be_bytes().to_vec();
    body.extend_from_slice(one.as_bytes());
    let head = body.len();
    body.extend_from_slice(&data);
    assert_eq!(post(&server, UPLOAD_PATH, b"\0\x01xx")?.0, 401);
    let (status, reply) = post(&server, UPLOAD_PATH, &body)?;
    assert_eq!(status, 200);
    let blob = decode_admitted::<JobBlob>(&reply, DecodeBudget::STORED)?;
    let mut extra = body.clone();
    extra.truncate(head);
    extra.extend(pack_of(2, 7, SMALLEST)?);
    assert_eq!(post(&server, UPLOAD_PATH, &extra)?.0, 413);
    body.resize(head + (4 << 20) + 1, 1);
    assert_eq!(post(&server, UPLOAD_PATH, &body)?.0, 413);
    let completion = |lease: &SignedJobLease| -> Test<Vec<u8>> {
        Ok(encode_column(&JobCompletion {
            lease: RawBytes::try_new(lease.as_bytes().to_vec())?,
            output: RawBytes::try_new(Parts::<Field>::new(vec![blob]).encode(&true)?)?,
        })?
        .into_vec())
    };
    assert_eq!(post(&server, COMPLETE_PATH, &completion(two)?)?.0, 400);
    // A valid lease with an oversized descriptor is refused before
    // interpreting it, even though the envelope fits.
    let oversized = encode_column(&JobCompletion {
        lease: RawBytes::try_new(one.as_bytes())?,
        output: RawBytes::try_new(vec![0; 129])?,
    })?;
    assert_eq!(post(&server, COMPLETE_PATH, oversized.as_bytes())?.0, 413);
    assert_eq!(
        post(
            &server,
            COMPLETE_PATH,
            &vec![0; MAX_COMPLETION_BODY_BYTES + 1]
        )?
        .0,
        413
    );
    w.advance(Duration::from_secs(10))?;
    let heartbeat = JobHeartbeat::Progress {
        lease: RawBytes::try_new(one.as_bytes().to_vec())?,
        progress: Some(JobProgress { basis_points: 2500 }),
    };
    let (status, renewed) = post(
        &server,
        HEARTBEAT_PATH,
        encode_column(&heartbeat)?.as_bytes(),
    )?;
    assert_eq!(status, 200);
    let renewed = SignedJobLease::from_bytes(&renewed);
    let regressing = JobHeartbeat::Progress {
        lease: RawBytes::try_new(renewed.as_bytes().to_vec())?,
        progress: Some(JobProgress { basis_points: 2499 }),
    };
    assert_eq!(
        post(
            &server,
            HEARTBEAT_PATH,
            encode_column(&regressing)?.as_bytes()
        )?
        .0,
        400
    );
    assert_eq!(post(&server, COMPLETE_PATH, &completion(one)?)?.0, 409);
    assert_eq!(post(&server, COMPLETE_PATH, &completion(&renewed)?)?.0, 200);
    assert_eq!(post(&server, COMPLETE_PATH, &completion(&renewed)?)?.0, 200);
    let other = w.jobs.verify(two)?.job();
    w.jobs.cancel(w.people.ana, other)?;
    for poll in [
        JobHeartbeat::Progress {
            lease: RawBytes::try_new(two.as_bytes().to_vec())?,
            progress: None,
        },
        JobHeartbeat::CancelAck {
            lease: RawBytes::try_new(two.as_bytes().to_vec())?,
        },
    ] {
        assert_eq!(
            post(&server, HEARTBEAT_PATH, encode_column(&poll)?.as_bytes())?,
            (200, Vec::new())
        );
    }
    assert_eq!(s.status(other)?, JobStatus::Cancelled { attempt: 1 });
    drop(server);
    w.home.checkpoint()?;
    let s = s.reopen()?;
    let reader = s.session(s.w.people.reader)?;
    let [field] = solved(&reader)?[..] else {
        return Err("one solved field".into());
    };
    assert!(reader.pin()?.part::<Tile>(field, 1)? == tile);
    Ok(())
}

#[test]
fn live_heartbeats_outlast_the_probe_budget_without_releasing_the_claim() -> Test {
    let w = World::new()?;
    let (mut worker, rx) = w.worker()?;
    let job = w.request_with(
        10,
        JobOptions {
            authority: w.workload(),
            timeout: Duration::from_secs(900),
            max_attempts: 1,
        },
    )?;
    worker.drain_due()?;
    let mut signed = rx.try_recv()?.lease;
    let effect = w.jobs.verify(&signed)?.effect();
    for step in 1..=13 {
        w.pump(&mut worker, Duration::from_secs(600))?;
        let old = w.jobs.verify(&signed)?;
        let progress = JobProgress {
            basis_points: step * 500,
        };
        let Heartbeat::Renewed(next) = w.jobs.heartbeat(&old, Some(progress))? else {
            return Err("cancelled".into());
        };
        assert!(matches!(
            w.jobs.heartbeat(&old, None),
            Err(Error::StaleAttempt)
        ));
        let token = w.jobs.verify(&next)?;
        assert_eq!((token.attempt(), token.effect()), (1, effect));
        assert_eq!(
            token.expires_at().unix_micros() - w.home.clock()?.unix_micros(),
            900_000_000
        );
        assert_eq!(
            w.jobs.status(&w.home.session(w.people.ana)?, job)?,
            JobStatus::Running {
                attempt: 1,
                progress
            }
        );
        signed = next;
    }
    let token = w.jobs.verify(&signed)?;
    for basis_points in [6499, 10001] {
        assert!(matches!(
            w.jobs.heartbeat(&token, Some(JobProgress { basis_points })),
            Err(Error::InvalidProgress)
        ));
    }
    assert!(rx.try_recv().is_err());
    w.jobs.complete::<Render>(token, &4)?;
    assert_eq!(w.renderings()?, 1);
    Ok(())
}

#[test]
fn only_requester_cancels_and_ack_or_expiry_closes_without_reissue() -> Test {
    let s = Staging::new()?;
    let w = &s.w;
    let ask = |quote| -> Test<_> {
        let options = JobOptions {
            authority: w.workload(),
            timeout: LEASE,
            max_attempts: 3,
        };
        Ok(w.ask::<Export>(Quote::of(quote), options)?.1)
    };
    let pending = ask(1)?;
    assert!(matches!(
        w.jobs.cancel(w.people.reader, pending),
        Err(Error::UnknownJob)
    ));
    assert_eq!(
        w.jobs.cancel(w.people.ana, pending)?,
        JobStatus::Cancelled { attempt: 0 }
    );
    let job = ask(2)?;
    let (mut worker, rx) = s.worker::<Export>()?;
    worker.drain_due()?;
    let lease = rx.try_recv()?;
    let token = w.jobs.verify(&lease)?;
    assert_eq!(token.job(), job);
    assert!(rx.try_recv().is_err());
    assert!(w.jobs.acknowledge_cancel(&token).is_err());
    let (blob, ledger) = w
        .jobs
        .upload::<Export>(&token, &worth_jobs::pack_v1(&[(1, &[7; 65537])])?)?;
    assert_eq!(
        (ledger.work_units(), ledger.charged_bytes().get()),
        (2, 65537)
    );
    assert_eq!(
        w.jobs.cancel(w.people.ana, job)?,
        JobStatus::Cancelling { attempt: 1 }
    );
    assert_eq!(
        w.home
            .storage()
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?
            .chunks_removed,
        2
    );
    assert!(matches!(
        w.jobs.heartbeat(&token, None)?,
        Heartbeat::Cancelling
    ));
    assert!(matches!(
        w.jobs.upload::<Export>(&token, &pack_of(2, 7, SMALLEST)?),
        Err(Error::JobEnded)
    ));
    assert!(matches!(
        w.jobs
            .complete_with::<Export>(w.jobs.verify(&lease)?, &true, Parts::new(vec![blob])),
        Err(Error::JobEnded)
    ));
    w.jobs.acknowledge_cancel(&token)?;
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Cancelled { attempt: 1 }
    );
    let abandoned = ask(3)?;
    worker.drain_due()?;
    let third = rx.try_recv()?;
    w.jobs.cancel(w.people.ana, abandoned)?;
    drop(worker);
    let s = s.reopen()?;
    let w = &s.w;
    assert!(w.jobs.verify(&third).is_err());
    let (mut worker, rx) = s.worker::<Export>()?;
    w.pump(&mut worker, LEASE * 3)?;
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, abandoned)?,
        JobStatus::Cancelled { attempt: 1 }
    );
    assert!(rx.try_recv().is_err());
    Ok(())
}

pub struct Archive;
impl WorthJob for Archive {
    const DESTINATION: u64 = Render::DESTINATION;
    const OPERATION: u64 = 82;
    const PURPOSE: PurposeId = RENDER_PURPOSE;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Answer = Scan;
}

mod request_limits;
