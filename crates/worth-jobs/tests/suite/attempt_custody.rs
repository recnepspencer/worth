//! Attachment and retirement in real admission transactions.
use super::staging_world::{Import, Staging};
use super::worker_control::{Artifact, Export};
use super::world::{attach, Render, RenderOutput, Test, SCOPE};
use std::io::Read;
use worth_jobs::{Error, JobStatus};
use worth_query_host::ReclaimLimits;

#[test]
fn unused_tickets_are_reclaimed_even_before_the_next_probe() -> Test {
    let s = Staging::new()?;
    let lease = s.leases::<Render>(&[1], s.w.workload())?.remove(0);
    let jobs = &s.w.jobs;
    let token = jobs.verify(&lease)?;
    for i in 0..16 {
        jobs.upload::<Render>(&token, &[i])?;
    }
    assert!(matches!(
        jobs.upload::<Render>(&token, b"more"),
        Err(Error::BodyTooLarge)
    ));
    jobs.complete_job::<Render>(token, &RenderOutput { pages: 12 }, |d, o, _| attach(d, o))?;
    assert_eq!(
        s.w.home
            .storage()
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?
            .chunks_removed,
        16
    );
    Ok(())
}

#[test]
fn cancelling_while_the_attachment_is_drafted_fences_publication() -> Test {
    let s = Staging::new()?;
    let lease = s.leases::<Export>(&[1], s.w.workload())?.remove(0);
    let jobs = &s.w.jobs;
    let token = jobs.verify(&lease)?;
    let job = token.job();
    let (blob, _) = jobs.upload::<Export>(&token, b"racing result")?;
    let mut drafted = false;
    let result = jobs.complete_job::<Export>(token, &blob, |d, blob, tickets| {
        let id = d.in_scope(SCOPE).insert(Artifact { data: None })?;
        d.attach_blob(id, Artifact::DATA, tickets.resolve(*blob)?)?;
        drafted = true;
        jobs.cancel(s.w.people.ana, job)?;
        Ok(())
    });
    assert!(drafted);
    assert!(matches!(result, Err(Error::JobEnded)), "{result:?}");
    assert_eq!(jobs.status(job)?, JobStatus::Cancelling { attempt: 1 });
    assert_eq!(
        s.w.home
            .storage()
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?
            .chunks_removed,
        1
    );
    Ok(())
}

#[test]
fn quarantined_blob_opens_on_the_intake_alone() -> Test {
    let s = Staging::new()?;
    let lease = s.imported::<Import>(&[1])?.remove(0);
    let token = s.w.jobs.verify(&lease)?;
    let (blob, _) = s.w.jobs.upload::<Import>(&token, b"review me")?;
    let mut row = None;
    let receipt =
        s.w.jobs
            .complete_job::<Import>(token, &RenderOutput { pages: 3 }, |d, _, tickets| {
                let id = d.in_scope(SCOPE).insert(Artifact { data: None })?;
                d.attach_blob(id, Artifact::DATA, tickets.resolve(blob)?)?;
                row = Some(id);
                Ok(())
            })?;
    let id = row.ok_or("no row")?;
    let reader = s.session(s.w.people.reader)?;
    assert!(reader.blobs().open(id, Artifact::DATA).is_err());
    reader
        .branches()
        .switch(receipt.intake.ok_or("no intake")?)?;
    let mut data = Vec::new();
    reader
        .blobs()
        .open(id, Artifact::DATA)?
        .ok_or("no data")?
        .read_to_end(&mut data)?;
    assert_eq!(data, b"review me");
    Ok(())
}
