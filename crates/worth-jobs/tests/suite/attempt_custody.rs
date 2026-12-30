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
    assert_eq!(
        jobs.status(&s.session(s.w.people.ana)?, job)?,
        JobStatus::Cancelling { attempt: 1 }
    );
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

#[test]
fn count_and_byte_budgets_refuse_before_allocating_another_chunk() -> Test {
    let s = Staging::new()?;
    let leases = s.leases::<Export>(&[1, 2], s.w.workload())?;
    let jobs = &s.w.jobs;
    for (lease, (count, size)) in leases.iter().zip([(256, 1), (2, 2 << 20)]) {
        let token = jobs.verify(lease)?;
        for byte in (0..=255).take(count) {
            jobs.upload::<Export>(&token, &vec![byte; size])?;
        }
        assert!(matches!(
            jobs.upload::<Export>(&token, b"over"),
            Err(Error::BodyTooLarge)
        ));
        jobs.cancel(s.w.people.ana, token.job())?;
        assert_eq!(
            s.w.home
                .storage()
                .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?
                .chunks_removed,
            u64::try_from(count)?
        );
    }
    Ok(())
}

#[test]
fn racing_uploads_cannot_both_spend_the_last_byte() -> Test {
    let s = Staging::new()?;
    let lease = s.leases::<Export>(&[1], s.w.workload())?.remove(0);
    let jobs = &s.w.jobs;
    let token = jobs.verify(&lease)?;
    jobs.upload::<Export>(&token, &vec![0; (4 << 20) - 1])?;
    let gate = std::sync::Barrier::new(2);
    let send = |byte| {
        gate.wait();
        jobs.upload::<Export>(&token, &[byte]).map(|_| ())
    };
    let (first, second) = std::thread::scope(|scope| {
        let other = scope.spawn(|| send(1));
        (send(2), other.join())
    });
    let second = second.map_err(|_| "upload thread failed")?;
    assert!(matches!(
        (first, second),
        (Ok(()), Err(Error::BodyTooLarge)) | (Err(Error::BodyTooLarge), Ok(()))
    ));
    jobs.cancel(s.w.people.ana, token.job())?;
    let storage = s.w.home.storage();
    storage.reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
    assert_eq!(storage.scrub_step(1)?.chunks_checked, 0);
    Ok(())
}

#[derive(worth_query_decl::WorthSchema)]
#[worth(entity = "desk.worker", principal)]
pub struct Worker {
    pub active: bool,
}

#[derive(worth_query_decl::WorthSchema)]
#[worth(entity = "desk.published", witnessed)]
pub struct Published {
    pub data: Option<worth_query_decl::BlobField<RenderOutput>>,
}

#[test]
fn admission_attaches_the_worker_ticket_under_its_placed_agent_and_input() -> Test {
    use super::world::{Attach, Rendering};
    let s = Staging::new()?;
    let agent = s.w.people.robot;
    let input = s
        .session(agent)?
        .act::<Attach, _>(worth_query_host::Run::Fresh, agent, None, |d| {
            d.in_scope(SCOPE)
                .place_principal(agent, Worker { active: true })?;
            d.insert(Rendering { pages: 2 })
        })?
        .executed()?
        .0;
    let lease = s.leases::<Export>(&[1], s.w.workload())?.remove(0);
    let jobs = &s.w.jobs;
    let token = jobs.verify(&lease)?;
    let (blob, _) = jobs.upload::<Export>(&token, b"worker output")?;
    let mut row = None;
    jobs.complete_job::<Export>(token, &blob, |d, blob, tickets| {
        let id = d.insert_witnessed(b"output", Published { data: None }, &[input.id()])?;
        d.attach_blob(id, Published::DATA, tickets.resolve(*blob)?)?;
        row = Some(id);
        Ok(())
    })?;
    let row = row.ok_or("missing output")?;
    let mut data = Vec::new();
    s.session(s.w.people.reader)?
        .pin()?
        .open_blob(row, Published::DATA)?
        .ok_or("missing attachment")?
        .read_to_end(&mut data)?;
    assert_eq!(data, b"worker output");

    use worth_query_host::{Ability, Grant, GrantTarget, Rights};
    let reader = s.w.people.reader;
    let g = s.w.home.governance();
    g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"reader"))?;
    g.grant(&Grant::allow(
        g.grant_id(b"input only"),
        reader,
        Rights::of(&[Ability::Read]),
        GrantTarget::Entity(input.id()),
    ))?;
    let partial = s.session(reader)?.pin()?;
    assert!(partial.exists(input)?);
    assert!(!partial.exists(row)?);
    assert!(
        matches!(partial.open_blob(row, Published::DATA), Err(worth_query_host::Error::NotFound(id)) if id == row.id())
    );
    Ok(())
}
