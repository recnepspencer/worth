//! Authority is decided again at admission, on the home clock: once the
//! agent or the user who delegated to it is deactivated, or the delegated
//! grant is revoked or lapses, the job ends refused and `MAIN` is
//! untouched.
use std::time::Duration;

use worth_jobs::{Error, JobId, JobStatus, LeasedJob};
use worth_query_decl::{Ability, Rights};
use worth_query_host::{Grant, GrantTarget};
use worth_query_ops::EffectState;
use worth_query_ops::HomeWorker;

use super::world::{Desk, Render, Test, World, SCOPE};

type Worker = HomeWorker<'static, Desk>;

const OUT: u32 = 3;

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
    let result = w.jobs.complete::<Render>(token, &OUT);
    assert!(matches!(result, Err(Error::JobEnded)), "{result:?}");
    check_refused(w, job)?;
    assert_eq!(w.renderings()?, 0);
    w.pump(worker, Duration::from_secs(10))?;
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .effect(effect)?
            .state(),
        EffectState::Completed
    );
    // Presenting it again finds the job ended.
    let again = w
        .jobs
        .complete::<Render>(w.jobs.verify(&leased.lease)?, &OUT);
    assert!(matches!(again, Err(Error::JobEnded)), "{again:?}");
    Ok(())
}

#[test]
fn a_delegated_job_lands_while_its_delegation_stands() -> Test {
    let w = World::new()?;
    let (_worker, job, leased) = leased(&w, true)?;
    let token = w.jobs.verify(&leased.lease)?;
    assert_eq!(token.agent(), w.people.bot);
    w.jobs.complete::<Render>(token, &OUT)?;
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
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.people.ana)?;
    refused(&w, &mut worker, job, &leased)
}

#[test]
fn revoking_the_delegated_grant_mid_flight_refuses_the_result() -> Test {
    let w = World::new()?;
    let (mut worker, job, leased) = leased(&w, true)?;
    w.home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(SCOPE),
            worth_query_host::grant_named(b"bot<-ana"),
        )
    })?;
    refused(&w, &mut worker, job, &leased)
}

#[test]
fn a_delegated_grant_lapsing_before_admission_refuses_the_result() -> Test {
    let w = World::new()?;
    let lapse = w
        .home
        .clock()?
        .checked_add_whole_micros(Duration::from_secs(10))?;
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    w.home.govern(|tx| {
        tx.grant(
            &Grant::allow(
                worth_query_host::grant_named(b"bot<-ana"),
                w.people.bot,
                rows,
                GrantTarget::Scope(SCOPE),
            )
            .delegated_from(worth_query_host::grant_named(b"ana"))
            .expiring_at(lapse),
        )
    })?;
    let (mut worker, job, leased) = leased(&w, true)?;
    w.advance(Duration::from_secs(11))?;
    refused(&w, &mut worker, job, &leased)
}

#[test]
fn deactivating_a_workload_agent_mid_flight_refuses_the_result() -> Test {
    let w = World::new()?;
    let (mut worker, job, leased) = leased(&w, false)?;
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.people.robot)?;
    refused(&w, &mut worker, job, &leased)
}

#[test]
fn a_refused_job_is_never_sent_again() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request(1, w.delegated())?;
    worker.drain_due()?;
    let leased = leases.try_recv()?;
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .deactivate_principal(w.people.ana)?;
    refused(&w, &mut worker, job, &leased)?;
    w.pump(&mut worker, Duration::from_secs(600))?;
    assert!(leases.try_recv().is_err());
    check_refused(&w, job)?;
    Ok(())
}

#[test]
fn the_agents_own_rights_never_stand_in_for_a_revoked_delegation() -> Test {
    let w = World::new()?;
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"bot"),
            w.people.bot,
            rows,
            GrantTarget::Scope(SCOPE),
        ))
    })?;
    let (mut worker, job, leased) = leased(&w, true)?;
    w.home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(SCOPE),
            worth_query_host::grant_named(b"bot<-ana"),
        )
    })?;
    refused(&w, &mut worker, job, &leased)
}

#[test]
fn the_agents_own_rights_never_stand_in_for_a_lapsed_delegation() -> Test {
    let w = World::new()?;
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"bot"),
            w.people.bot,
            rows,
            GrantTarget::Scope(SCOPE),
        ))
    })?;
    let lapse = w
        .home
        .clock()?
        .checked_add_whole_micros(Duration::from_secs(10))?;
    w.home.govern(|tx| {
        tx.grant(
            &Grant::allow(
                worth_query_host::grant_named(b"bot<-ana"),
                w.people.bot,
                rows,
                GrantTarget::Scope(SCOPE),
            )
            .delegated_from(worth_query_host::grant_named(b"ana"))
            .expiring_at(lapse),
        )
    })?;
    let (mut worker, job, leased) = leased(&w, true)?;
    w.advance(Duration::from_secs(11))?;
    refused(&w, &mut worker, job, &leased)
}

/// Gives `bot` its own rights on the scope, beside Ana's delegation, so
/// only the delegation's own standing can refuse its admissions.
fn own_rights(w: &World) -> Test {
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"bot"),
            w.people.bot,
            rows,
            GrantTarget::Scope(SCOPE),
        ))
    })?;
    Ok(())
}

/// Presents `leased`'s result, running `race` once while the admission is
/// drafted, and requires it refused for authority with nothing on `MAIN`.
fn refused_in_flight(w: &World, leased: &LeasedJob<Render>, race: impl FnOnce() -> Test) -> Test {
    let token = w.jobs.verify(&leased.lease)?;
    let job = token.job();
    let result = (w.hold).racing(|| w.jobs.complete::<Render>(token, &OUT), race)?;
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
        Ok(w.home
            .govern(|tx| {
                tx.revoke(
                    GrantTarget::Scope(SCOPE),
                    worth_query_host::grant_named(b"bot<-ana"),
                )
            })
            .map(|_| ())?)
    })
}

#[test]
fn deactivating_the_grantor_while_its_admission_is_drafted_lands_nothing() -> Test {
    let w = World::new()?;
    own_rights(&w)?;
    let (_worker, _, leased) = leased(&w, true)?;
    refused_in_flight(&w, &leased, || {
        Ok(worth_query_ops::OpsHome::new(&w.home)
            .governance()
            .deactivate_principal(w.people.ana)?)
    })
}

#[test]
fn a_delegation_lapsing_while_its_admission_is_drafted_lands_nothing() -> Test {
    let w = World::new()?;
    own_rights(&w)?;
    let lapse = w
        .home
        .clock()?
        .checked_add_whole_micros(Duration::from_secs(10))?;
    w.home.govern(|tx| {
        tx.grant(
            &Grant::allow(
                worth_query_host::grant_named(b"bot<-ana"),
                w.people.bot,
                Rights::of(&[Ability::Read, Ability::Write]),
                GrantTarget::Scope(SCOPE),
            )
            .delegated_from(worth_query_host::grant_named(b"ana"))
            .expiring_at(lapse),
        )
    })?;
    let (_worker, _, leased) = leased(&w, true)?;
    // The lease outlives the delegation: only the delegation's window
    // refuses the commit.
    refused_in_flight(&w, &leased, || w.advance(Duration::from_secs(11)))
}

#[test]
fn deactivating_a_workload_agent_while_its_admission_is_drafted_lands_nothing() -> Test {
    let w = World::new()?;
    let (_worker, _, leased) = leased(&w, false)?;
    refused_in_flight(&w, &leased, || {
        Ok(worth_query_ops::OpsHome::new(&w.home)
            .governance()
            .deactivate_principal(w.people.robot)?)
    })
}
