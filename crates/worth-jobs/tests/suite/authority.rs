//! Authority is decided again at admission, on the home clock: once the
//! agent or the user who delegated to it is deactivated, or the delegated
//! grant is revoked or lapses, the job ends refused and `MAIN` is
//! untouched.
use std::time::Duration;

use worth_jobs::{Error, JobId, JobStatus, LeasedJob};
use worth_query_host::{Ability, EffectState, Grant, GrantTarget, HomeWorker, Rights};

use super::world::{attach, Desk, Render, RenderOutput, Test, World, SCOPE};

type Worker = HomeWorker<'static, Desk>;

const OUT: RenderOutput = RenderOutput { pages: 3 };

fn leased(w: &World, delegated: bool) -> Test<(Worker, JobId, LeasedJob<Render>)> {
    let (mut worker, leases) = w.worker()?;
    let authority = if delegated {
        w.delegated()
    } else {
        w.workload()
    };
    let job = w.request(1, authority)?;
    worker.drain_due()?;
    Ok((worker, job, leases.try_recv()?))
}

/// Presents `leased`'s result and requires it refused for authority, with
/// the job ended and its effect settled, and nothing on `MAIN`.
fn refused(w: &World, worker: &mut Worker, job: JobId, leased: &LeasedJob<Render>) -> Test {
    let token = w.jobs.verify(&leased.lease)?;
    let effect = token.effect();
    let result = w.jobs.complete_job::<Render>(token, &OUT, attach);
    assert!(matches!(result, Err(Error::RefusedAuthority)), "{result:?}");
    assert_eq!(
        w.jobs.status(job)?,
        JobStatus::RefusedAuthority { attempt: 1 }
    );
    assert_eq!(w.renderings()?, 0);
    w.pump(worker, Duration::from_secs(10))?;
    assert_eq!(
        w.home.effects().effect(effect)?.state(),
        EffectState::Completed
    );
    // Presenting it again finds the job ended.
    let again = w
        .jobs
        .complete_job::<Render>(w.jobs.verify(&leased.lease)?, &OUT, attach);
    assert!(matches!(again, Err(Error::JobEnded)), "{again:?}");
    Ok(())
}

#[test]
fn a_delegated_job_lands_while_its_delegation_stands() -> Test {
    let w = World::new()?;
    let (_worker, job, leased) = leased(&w, true)?;
    let token = w.jobs.verify(&leased.lease)?;
    assert_eq!(token.agent(), w.people.bot);
    w.jobs.complete_job::<Render>(token, &OUT, attach)?;
    assert_eq!(w.jobs.status(job)?, JobStatus::Completed { attempt: 1 });
    assert_eq!(w.renderings()?, 1);
    Ok(())
}

#[test]
fn deactivating_the_delegating_user_mid_flight_refuses_the_result() -> Test {
    let w = World::new()?;
    let (mut worker, job, leased) = leased(&w, true)?;
    w.home.governance().deactivate_principal(w.people.ana)?;
    refused(&w, &mut worker, job, &leased)
}

#[test]
fn revoking_the_delegated_grant_mid_flight_refuses_the_result() -> Test {
    let w = World::new()?;
    let (mut worker, job, leased) = leased(&w, true)?;
    let g = w.home.governance();
    g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"bot<-ana"))?;
    refused(&w, &mut worker, job, &leased)
}

#[test]
fn a_delegated_grant_lapsing_before_admission_refuses_the_result() -> Test {
    let w = World::new()?;
    let g = w.home.governance();
    let lapse = w
        .home
        .clock()?
        .checked_add_whole_micros(Duration::from_secs(10))?;
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    g.grant(
        &Grant::allow(
            g.grant_id(b"bot<-ana"),
            w.people.bot,
            rows,
            GrantTarget::Scope(SCOPE),
        )
        .delegated_from(g.grant_id(b"ana"))
        .expiring_at(lapse),
    )?;
    let (mut worker, job, leased) = leased(&w, true)?;
    w.advance(Duration::from_secs(11))?;
    refused(&w, &mut worker, job, &leased)
}

#[test]
fn deactivating_a_workload_agent_mid_flight_refuses_the_result() -> Test {
    let w = World::new()?;
    let (mut worker, job, leased) = leased(&w, false)?;
    w.home.governance().deactivate_principal(w.people.robot)?;
    refused(&w, &mut worker, job, &leased)
}

#[test]
fn a_refused_job_is_never_sent_again() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request(1, w.delegated())?;
    worker.drain_due()?;
    let leased = leases.try_recv()?;
    w.home.governance().deactivate_principal(w.people.ana)?;
    refused(&w, &mut worker, job, &leased)?;
    w.pump(&mut worker, Duration::from_secs(600))?;
    assert!(leases.try_recv().is_err());
    assert_eq!(
        w.jobs.status(job)?,
        JobStatus::RefusedAuthority { attempt: 1 }
    );
    Ok(())
}

#[test]
fn the_agents_own_rights_never_stand_in_for_a_revoked_delegation() -> Test {
    let w = World::new()?;
    let g = w.home.governance();
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    g.grant(&Grant::allow(
        g.grant_id(b"bot"),
        w.people.bot,
        rows,
        GrantTarget::Scope(SCOPE),
    ))?;
    let (mut worker, job, leased) = leased(&w, true)?;
    g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"bot<-ana"))?;
    refused(&w, &mut worker, job, &leased)
}

#[test]
fn the_agents_own_rights_never_stand_in_for_a_lapsed_delegation() -> Test {
    let w = World::new()?;
    let g = w.home.governance();
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    g.grant(&Grant::allow(
        g.grant_id(b"bot"),
        w.people.bot,
        rows,
        GrantTarget::Scope(SCOPE),
    ))?;
    let lapse = w
        .home
        .clock()?
        .checked_add_whole_micros(Duration::from_secs(10))?;
    g.grant(
        &Grant::allow(
            g.grant_id(b"bot<-ana"),
            w.people.bot,
            rows,
            GrantTarget::Scope(SCOPE),
        )
        .delegated_from(g.grant_id(b"ana"))
        .expiring_at(lapse),
    )?;
    let (mut worker, job, leased) = leased(&w, true)?;
    w.advance(Duration::from_secs(11))?;
    refused(&w, &mut worker, job, &leased)
}
