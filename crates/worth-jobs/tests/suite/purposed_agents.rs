//! An agent whose `Enter` and `Read` stand only for its job's purpose, and
//! whose `Write` and `Commit` stand for none, runs the whole job: its
//! lease, the gate before the commit and the admission commit each read for
//! the job's purpose, and each write is judged for none. Bound to another
//! purpose its reads open nothing, and a write bound to one never lands.
//! No session reads the job's record, whatever it holds.
use std::time::Duration;

use worth_jobs::{Error, JobRun, JobStatus, LeasedJob};
use worth_query_host::{
    Ability, Error as HomeError, Grant, GrantTarget, PurposeId, Rights, Value, MAIN,
};

use super::world::{attach, Render, RenderOutput, Test, World, RENDER_PURPOSE, SCOPE};

const OUT: RenderOutput = RenderOutput { pages: 3 };

/// The robot's grants again, its reads bound to `reads` and its writes to
/// `writes`.
pub(super) fn bind(w: &World, reads: Option<PurposeId>, writes: Option<PurposeId>) -> Test {
    let g = w.home.governance();
    let main = GrantTarget::Branch(MAIN);
    let scope = GrantTarget::Scope(SCOPE);
    for (id, abilities, target, purpose) in [
        (
            "robot@main",
            &[Ability::Commit, Ability::Write][..],
            main,
            None,
        ),
        (
            "robot@main:reads",
            &[Ability::Enter, Ability::Read],
            main,
            reads,
        ),
        ("robot", &[Ability::Write], scope, writes),
        ("robot:reads", &[Ability::Read], scope, reads),
    ] {
        let id = g.grant_id(id.as_bytes());
        let allow = Grant::allow(id, w.people.robot, Rights::of(abilities), target);
        g.grant(&purpose.map_or(allow, |purpose| allow.for_purpose(purpose)))?;
    }
    Ok(())
}

fn leased(w: &World) -> Test<Option<LeasedJob<Render>>> {
    let (mut worker, leases) = w.worker()?;
    w.request(1, w.workload())?;
    worker.drain_due()?;
    Ok(leases.try_recv().ok())
}

#[test]
fn an_agent_reading_only_for_the_jobs_purpose_is_leased_gated_and_admitted() -> Test {
    let w = World::new()?;
    bind(&w, Some(RENDER_PURPOSE), None)?;
    let leased = leased(&w)?.ok_or("a lease")?;
    let token = w.jobs.verify(&leased.lease)?;
    let job = token.job();
    w.jobs.heartbeat(&token, None)?;
    let landed = w
        .jobs
        .complete_job::<Render>(token, &OUT, |d, output, _| attach(d, output))?;
    assert_eq!(landed.origin, MAIN);
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Completed { attempt: 1 }
    );
    assert_eq!(w.renderings()?, 1);
    Ok(())
}

#[test]
fn an_agent_reading_for_another_purpose_is_never_leased() -> Test {
    let w = World::new()?;
    bind(&w, Some(PurposeId::new(99)), None)?;
    assert!(leased(&w)?.is_none());
    assert_eq!(w.renderings()?, 0);
    Ok(())
}

#[test]
fn a_write_right_bound_to_the_jobs_own_purpose_lands_nothing() -> Test {
    let w = World::new()?;
    bind(&w, Some(RENDER_PURPOSE), Some(RENDER_PURPOSE))?;
    let leased = leased(&w)?.ok_or("a lease")?;
    let token = w.jobs.verify(&leased.lease)?;
    let refused = w
        .jobs
        .complete_job::<Render>(token, &OUT, |d, output, _| attach(d, output));
    assert!(matches!(refused, Err(Error::JobEnded)), "{refused:?}");
    assert_eq!(w.renderings()?, 0);
    Ok(())
}

/// The commit tells a branch right lost while it was drafted, which ends
/// the job refused, from a dispatch withdrawn meanwhile, which finds it
/// ended: only the first is a refusal of the agent.
#[test]
fn a_right_lost_mid_draft_refuses_the_job_and_a_withdrawn_dispatch_ends_it() -> Test {
    let race = |race: &dyn Fn(&World, worth_jobs::JobId) -> Result<(), Error>| -> Test<_> {
        let w = World::new()?;
        bind(&w, Some(RENDER_PURPOSE), None)?;
        let leased = leased(&w)?.ok_or("a lease")?;
        let token = w.jobs.verify(&leased.lease)?;
        let (job, mut raced) = (token.job(), false);
        let answer = w.jobs.complete_job::<Render>(token, &OUT, |d, output, _| {
            if !std::mem::replace(&mut raced, true) {
                race(&w, job)?;
            }
            attach(d, output)
        });
        assert_eq!(w.renderings()?, 0);
        Ok((
            answer.map(drop),
            w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        ))
    };
    let (revoked, status) = race(&|w, _| {
        let g = w.home.governance();
        let main = GrantTarget::Branch(MAIN);
        Ok(g.revoke(main, g.grant_id(b"robot@main:reads"))?)
    })?;
    assert!(matches!(revoked, Err(Error::JobEnded)), "{revoked:?}");
    assert_eq!(status, JobStatus::RefusedAuthority { attempt: 1 });
    let (withdrawn, status) = race(&|w, _| {
        w.advance(Duration::from_secs(1))
            .map_err(|_| Error::InvalidConfig)?;
        w.home
            .effects()
            .drive_effects(&super::epochs::Confirms, 1)?;
        Ok(())
    })?;
    assert!(matches!(withdrawn, Err(Error::JobEnded)), "{withdrawn:?}");
    assert!(
        matches!(status, JobStatus::Running { attempt: 1, .. }),
        "{status:?}"
    );
    Ok(())
}

#[test]
fn a_jobs_record_opens_to_no_session_whatever_its_branch_rights() -> Test {
    let w = World::new()?;
    w.request(1, w.workload())?;
    let key = [Value::Bytes(worth_value::InlineBytes::try_new(vec![
        0;
        32
    ])?)];
    for who in [w.people.ana, w.people.robot, w.people.reader] {
        // Refused before the key is looked up, so alike for every job.
        let session = w.home.session(who)?;
        let refused = session.record::<JobRun>(&key);
        let refused = refused.map(|_| ());
        assert!(
            matches!(
                refused,
                Err(HomeError::AccessDenied {
                    record: "worth.jobs.run"
                })
            ),
            "{refused:?}"
        );
    }
    Ok(())
}
