//! `POST /jobs/complete`: a remote worker's result is admitted exactly as a
//! local one, and each refusal answers its own status.
use std::time::Duration;

use worth_http::{
    AuthenticatedCaller, HttpAuthenticator, HttpLimits, WorthHttpRouter, WorthHttpServer,
};
use worth_jobs::{Error, JobCompletion, JobCompletionReceipt, JobStatus, COMPLETE_PATH};
use worth_query_decl::Timestamp;
use worth_query_host::RawBytes;
use worth_value::{decode_admitted, encode_column, DecodeBudget};

use super::world::{Desk, Render, Test, World, LEASE};

const PATIENCE: Duration = Duration::from_secs(10);

/// No caller signs in: a completion authenticates by its lease alone.
pub struct Nobody;

impl HttpAuthenticator for Nobody {
    fn authenticate(&self, _: &http::HeaderMap, _: Timestamp) -> Option<AuthenticatedCaller> {
        None
    }
}

pub(super) fn server(w: &World) -> Test<WorthHttpServer<Desk>> {
    let mut routes = WorthHttpRouter::<Desk>::new();
    let completions = w.jobs.completions().kind::<Render>()?;
    assert!(matches!(
        w.jobs.completions().kind::<Render>()?.kind::<Render>(),
        Err(Error::InvalidConfig)
    ));
    completions.mount(&mut routes)?;
    let limits = HttpLimits {
        max_body_bytes: routes.required_body_bytes(),
        ..Default::default()
    };
    Ok(WorthHttpServer::new(
        w.home.clone(),
        routes,
        Nobody,
        limits,
    )?)
}

/// Posts `body` to the completion route and answers its status and body.
fn post(server: &WorthHttpServer<Desk>, body: &[u8]) -> Test<(u16, Vec<u8>)> {
    let mut request = format!(
        "POST {COMPLETE_PATH} HTTP/1.1\r\nHost: jobs.example.com\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    request.extend_from_slice(body);
    exchange(server, &request)
}

/// Sends one whole `request` and answers the response's status and body.
pub fn exchange<P: worth_query_decl::WorthProgram>(
    server: &WorthHttpServer<P>,
    request: &[u8],
) -> Test<(u16, Vec<u8>)> {
    let mut r = server.reactor()?;
    let id = r.connect(None)?;
    let (mut out, mut rest) = (Vec::new(), request);
    for _ in 0..2048 {
        let p = r.step(id, rest, &mut out)?;
        rest = rest.split_at(p.consumed).1;
        let idle = rest.is_empty() && !p.wants_write && !p.needs_step;
        if p.closed || (idle && answered(&out)) {
            r.disconnect(id);
            let at = out
                .windows(4)
                .position(|s| s == b"\r\n\r\n")
                .ok_or("no head")?;
            let head = String::from_utf8(out.get(..at).ok_or("head")?.to_vec())?;
            let status = head.split(' ').nth(1).ok_or("no status")?.parse()?;
            return Ok((status, out.get(at + 4..).ok_or("body")?.to_vec()));
        }
        if idle && !r.wait(Some(PATIENCE))? {
            return Err("the answer never came".into());
        }
    }
    Err("the exchange did not finish".into())
}

/// Whether `out` holds a whole response: its head and the body its
/// `Content-Length` promises.
fn answered(out: &[u8]) -> bool {
    let Some(at) = out.windows(4).position(|s| s == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(out.get(..at).unwrap_or_default()).to_ascii_lowercase();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|n| n.trim().parse::<usize>().ok())
        .unwrap_or(0);
    out.len() >= at + 4 + length
}

fn completion(lease: &[u8], output: &u32) -> Test<Vec<u8>> {
    let body = JobCompletion {
        lease: RawBytes::try_new(lease.to_vec())?,
        output: RawBytes::try_new(encode_column(output)?.into_vec())?,
    };
    Ok(encode_column(&body)?.into_vec())
}

#[test]
fn a_remote_completion_lands_once_and_each_refusal_answers_its_status() -> Test {
    let w = World::new()?;
    let server = server(&w)?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request(1, w.workload())?;
    worker.drain_due()?;
    let leased = leases.try_recv()?;
    let lease = leased.lease.as_bytes();
    let output = 6;

    assert_eq!(post(&server, b"not a completion")?.0, 400);
    let mut forged = lease.to_vec();
    if let Some(last) = forged.last_mut() {
        *last ^= 1;
    }
    assert_eq!(post(&server, &completion(&forged, &output)?)?.0, 401);
    assert_eq!(w.renderings()?, 0);

    let (status, body) = post(&server, &completion(lease, &output)?)?;
    assert_eq!(status, 200);
    let receipt = decode_admitted::<JobCompletionReceipt>(&body, DecodeBudget::STORED)?;
    assert_eq!(
        (receipt.origin, receipt.intake),
        (worth_query_host::MAIN.get(), None)
    );
    assert_eq!(
        (receipt.job, receipt.attempt, receipt.replayed),
        (job.to_bytes(), 1, false)
    );
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Completed { attempt: 1 }
    );
    assert_eq!(w.renderings()?, 1);

    let (status, body) = post(&server, &completion(lease, &output)?)?;
    assert_eq!(status, 200);
    assert!(decode_admitted::<JobCompletionReceipt>(&body, DecodeBudget::STORED)?.replayed);
    assert_eq!(post(&server, &completion(lease, &7)?)?.0, 409);
    w.advance(LEASE)?;
    assert_eq!(post(&server, &completion(lease, &output)?)?.0, 409);
    assert_eq!(w.renderings()?, 1);
    Ok(())
}

#[test]
fn a_remote_completion_refused_for_authority_lands_nothing() -> Test {
    let w = World::new()?;
    let server = server(&w)?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request(1, w.delegated())?;
    worker.drain_due()?;
    let leased = leases.try_recv()?;
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.people.ana)?;
    let body = completion(leased.lease.as_bytes(), &1)?;
    assert_eq!(post(&server, &body)?.0, 409);
    assert!(matches!(
        w.jobs.status(&w.home.session(w.people.ana)?, job),
        Err(worth_jobs::Error::UnknownJob)
    ));
    assert_eq!(w.renderings()?, 0);
    Ok(())
}

#[test]
fn landed_replay_hides_later_input_edits_from_the_supplier() -> Test {
    use super::input_blobs::{attach as source, issue, request};
    use worth_query_host::MAIN;
    use worth_query_open::BirthKey;

    let key = BirthKey::new([19; 32]).ok_or("nonzero simulation key")?;
    let twin = |edit| -> Test<Vec<u8>> {
        let w = World::with(worth_store::FaultPlan::none(), |config| {
            config.birth_key(key.clone())
        })?;
        let row = source(&w, MAIN, None, b"A")?;
        let job = request::<Render>(&w, MAIN, &[row], w.workload(), 3)?;
        let leased = issue(&w)?;
        let output = 6;
        let complete = || {
            let token = w.jobs.verify(&leased.lease)?;
            w.jobs.complete::<Render>(token, &output)
        };
        let first = complete()?;
        assert_eq!(first.job, job);
        assert!(first.stamp.is_some());
        if edit {
            source(&w, MAIN, Some(row), b"B")?;
        }
        let (status, body) = post(&server(&w)?, &completion(leased.lease.as_bytes(), &output)?)?;
        assert_eq!(status, 200);
        assert_eq!(
            complete()?,
            worth_jobs::JobAdmission {
                stamp: None,
                ..first
            }
        );
        assert_eq!(w.renderings()?, 1);
        Ok(body)
    };
    assert_eq!(twin(false)?, twin(true)?);
    Ok(())
}

/// The supplier learns that its job ended, never that the customer changed
/// what it was asked about.
#[test]
fn a_solver_that_returns_late_hears_only_that_its_job_ended() -> Test {
    use super::input_blobs::{attach, issue, request};
    use worth_query_host::MAIN;

    let late = |edited: bool| -> Test<(u16, Vec<u8>)> {
        let w = World::new()?;
        let row = attach(&w, MAIN, None, b"A")?;
        let job = request::<Render>(&w, MAIN, &[row], w.workload(), 3)?;
        let leased = issue(&w)?;
        if edited {
            attach(&w, MAIN, Some(row), b"B")?;
            attach(&w, MAIN, Some(row), b"A")?;
        } else {
            w.jobs.cancel(w.people.ana, job)?;
            let token = w.jobs.verify(&leased.lease)?;
            w.jobs.acknowledge_cancel(&token)?;
        }
        let reply = post(&server(&w)?, &completion(leased.lease.as_bytes(), &6)?)?;
        assert_eq!(w.renderings()?, 0);
        Ok(reply)
    };
    let edited = late(true)?;
    assert_eq!(edited.0, 409);
    assert_eq!(edited, late(false)?);
    Ok(())
}
