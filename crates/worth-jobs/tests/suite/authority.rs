//! Authority is decided again at admission, on the home clock: once the
//! agent or the user who delegated to it is deactivated, or the delegated
//! grant is revoked or lapses, the job ends refused and `MAIN` is
//! untouched.
use std::time::Duration;

use worth_jobs::{Error, JobId, JobStatus, LeasedJob};
use worth_query_host::{Ability, Draft, EffectState, Grant, GrantTarget, HomeWorker, Rights};

use super::world::{attach, Attach, Desk, Render, RenderOutput, Test, World, SCOPE};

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

fn check_refused(w: &World, job: JobId) -> Test {
    let viewer = w.home.session(w.people.ana)?;
    let active = w.home.govern_read(|g| g.principal_status(w.people.ana))?
        == worth_query_host::PrincipalStatus::Active;
    let status = w.jobs.status(&viewer, job);
    if active {
        assert_eq!(status?, JobStatus::RefusedAuthority { attempt: 1 });
    } else {
        assert!(matches!(status, Err(Error::UnknownJob)));
    }
    Ok(())
}

/// Presents `leased`'s result and requires it refused for authority, with
/// the job ended and its effect settled, and nothing on `MAIN`.
fn refused(w: &World, worker: &mut Worker, job: JobId, leased: &LeasedJob<Render>) -> Test {
    let token = w.jobs.verify(&leased.lease)?;
    let effect = token.effect();
    let result = w
        .jobs
        .complete_job::<Render>(token, &OUT, |d, o, _| attach(d, o));
    assert!(matches!(result, Err(Error::JobEnded)), "{result:?}");
    check_refused(w, job)?;
    assert_eq!(w.renderings()?, 0);
    w.pump(worker, Duration::from_secs(10))?;
    assert_eq!(
        w.home.effects().effect(effect)?.state(),
        EffectState::Completed
    );
    // Presenting it again finds the job ended.
    let again = w
        .jobs
        .complete_job::<Render>(w.jobs.verify(&leased.lease)?, &OUT, |d, o, _| attach(d, o));
    assert!(matches!(again, Err(Error::JobEnded)), "{again:?}");
    Ok(())
}

#[test]
fn a_delegated_job_lands_while_its_delegation_stands() -> Test {
    let w = World::new()?;
    let (_worker, job, leased) = leased(&w, true)?;
    let token = w.jobs.verify(&leased.lease)?;
    assert_eq!(token.agent(), w.people.bot);
    w.jobs
        .complete_job::<Render>(token, &OUT, |d, o, _| attach(d, o))?;
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::Completed { attempt: 1 }
    );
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
    check_refused(&w, job)?;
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

/// Gives `bot` its own rights on the scope, beside Ana's delegation, so
/// only the delegation's own standing can refuse its admissions.
fn own_rights(w: &World) -> Test {
    let g = w.home.governance();
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    g.grant(&Grant::allow(
        g.grant_id(b"bot"),
        w.people.bot,
        rows,
        GrantTarget::Scope(SCOPE),
    ))?;
    Ok(())
}

/// Presents `leased`'s result, running `race` once while the admission is
/// drafted, and requires it refused for authority with nothing on `MAIN`.
fn refused_in_flight(w: &World, leased: &LeasedJob<Render>, race: impl Fn() -> Test) -> Test {
    refused_writing(w, leased, race, attach)
}

/// As [`refused_in_flight`], for an admission writing as `write` does.
fn refused_writing(
    w: &World,
    leased: &LeasedJob<Render>,
    race: impl Fn() -> Test,
    write: fn(&mut Draft<'_, Desk, Attach>, &RenderOutput) -> Result<(), Error>,
) -> Test {
    let token = w.jobs.verify(&leased.lease)?;
    let job = token.job();
    let mut raced = false;
    let result = w.jobs.complete_job::<Render>(token, &OUT, |d, output, _| {
        if !raced {
            raced = true;
            race().map_err(|_| Error::InvalidConfig)?;
        }
        write(d, output)
    });
    assert!(raced);
    assert!(matches!(result, Err(Error::JobEnded)), "{result:?}");
    check_refused(w, job)?;
    assert_eq!(w.renderings()?, 0);
    Ok(())
}

#[test]
fn revoking_the_delegation_while_its_admission_is_drafted_lands_nothing() -> Test {
    let w = World::new()?;
    own_rights(&w)?;
    let (_worker, _, leased) = leased(&w, true)?;
    refused_in_flight(&w, &leased, || {
        let g = w.home.governance();
        Ok(g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"bot<-ana"))?)
    })
}

#[test]
fn deactivating_the_grantor_while_its_admission_is_drafted_lands_nothing() -> Test {
    let w = World::new()?;
    own_rights(&w)?;
    let (_worker, _, leased) = leased(&w, true)?;
    refused_in_flight(&w, &leased, || {
        Ok(w.home.governance().deactivate_principal(w.people.ana)?)
    })
}

#[test]
fn a_delegation_lapsing_while_its_admission_is_drafted_lands_nothing() -> Test {
    let w = World::new()?;
    own_rights(&w)?;
    let g = w.home.governance();
    let lapse = w
        .home
        .clock()?
        .checked_add_whole_micros(Duration::from_secs(10))?;
    g.grant(
        &Grant::allow(
            g.grant_id(b"bot<-ana"),
            w.people.bot,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(SCOPE),
        )
        .delegated_from(g.grant_id(b"ana"))
        .expiring_at(lapse),
    )?;
    let (_worker, _, leased) = leased(&w, true)?;
    // The lease outlives the delegation: only the delegation's window
    // refuses the commit.
    refused_in_flight(&w, &leased, || w.advance(Duration::from_secs(11)))
}

#[test]
fn a_delegation_lapsing_under_an_admission_writing_nothing_on_its_target_lands_nothing() -> Test {
    let w = World::new()?;
    let g = w.home.governance();
    let lapse = w
        .home
        .clock()?
        .checked_add_whole_micros(Duration::from_secs(10))?;
    g.grant(
        &Grant::allow(
            g.grant_id(b"bot<-ana"),
            w.people.bot,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(SCOPE),
        )
        .delegated_from(g.grant_id(b"ana"))
        .expiring_at(lapse),
    )?;
    let (_worker, _, leased) = leased(&w, true)?;
    // No write of the admission's own reads the delegation's target: only
    // the delegation's window, retained by the commit, refuses it.
    let nothing = |_: &mut Draft<'_, Desk, Attach>, _: &RenderOutput| Ok(());
    refused_writing(&w, &leased, || w.advance(Duration::from_secs(11)), nothing)?;
    let job = w.jobs.status(
        &w.home.session(w.people.ana)?,
        w.jobs.verify(&leased.lease)?.job(),
    )?;
    assert_eq!(job, JobStatus::RefusedAuthority { attempt: 1 });
    Ok(())
}

#[test]
fn deactivating_a_workload_agent_while_its_admission_is_drafted_lands_nothing() -> Test {
    let w = World::new()?;
    let (_worker, _, leased) = leased(&w, false)?;
    refused_in_flight(&w, &leased, || {
        Ok(w.home.governance().deactivate_principal(w.people.robot)?)
    })
}

#[test]
fn deactivating_a_workload_agent_under_an_admission_writing_only_its_record_lands_nothing() -> Test
{
    let w = World::new()?;
    let (_worker, _, leased) = leased(&w, false)?;
    // The admission writes nothing but the job's record: the action door,
    // which fences its actor's standing whatever it writes, refuses it.
    let nothing = |_: &mut Draft<'_, Desk, Attach>, _: &RenderOutput| Ok(());
    let deactivate = || Ok(w.home.governance().deactivate_principal(w.people.robot)?);
    refused_writing(&w, &leased, deactivate, nothing)
}
