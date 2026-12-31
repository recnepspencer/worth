//! An agent whose `Enter` and `Read` stand only for its job's purpose, and
//! whose `Commit` stands for none, runs the whole job: its lease, the gate
//! before the commit and the admission commit each read for the job's
//! purpose. Bound to another purpose its reads open nothing.
//! No session reads the job's record, whatever it holds.
use std::time::Duration;
use worth_query_ops::OpsSessionExt;

use worth_jobs::{Error, JobRun, JobStatus, LeasedJob};
use worth_query_decl::{Ability, PurposeId, Rights, Value};
use worth_query_host::{Grant, GrantTarget, MAIN};

use super::world::{Render, Test, World, RENDER_PURPOSE, SCOPE};

const OUT: u32 = 3;

/// The robot's grants again, its reads bound to `reads` and its writes to
/// `writes`.
pub(super) fn bind(w: &World, reads: Option<PurposeId>, writes: Option<PurposeId>) -> Test {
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
        let id = worth_query_host::grant_named(id.as_bytes());
        let allow = Grant::allow(id, w.people.robot, Rights::of(abilities), target);
        w.home
            .govern(|tx| tx.grant(&purpose.map_or(allow, |purpose| allow.for_purpose(purpose))))?;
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
    let landed = w.jobs.complete::<Render>(token, &OUT)?;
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

/// Asking named the agent: it lands the answer without a right to write
/// anything the question is about, though not without one to commit.
#[test]
fn an_agent_holding_no_write_of_its_own_still_lands_the_answer_it_was_asked_for() -> Test {
    for commits in [true, false] {
        let w = World::new()?;
        bind(&w, Some(RENDER_PURPOSE), None)?;
        w.home.govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"robot"),
            )
        })?;
        let own = if commits {
            Rights::of(&[Ability::Commit])
        } else {
            Rights::of(&[Ability::Write])
        };
        let main = GrantTarget::Branch(MAIN);
        w.home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"robot@main"),
                w.people.robot,
                own,
                main,
            ))
        })?;
        let leased = leased(&w)?.ok_or("a lease")?;
        let token = w.jobs.verify(&leased.lease)?;
        let landed = w.jobs.complete::<Render>(token, &OUT);
        if !commits {
            assert!(matches!(landed, Err(Error::JobEnded)), "{landed:?}");
        }
        assert_eq!(landed.is_ok(), commits);
        assert_eq!(w.renderings()?, usize::from(commits));
    }
    Ok(())
}

/// The commit tells a branch right lost while it was drafted, which ends
/// the job refused, from a dispatch withdrawn meanwhile, which finds it
/// ended: only the first is a refusal of the agent.
#[test]
fn a_right_lost_mid_draft_refuses_the_job_and_a_withdrawn_dispatch_ends_it() -> Test {
    let race = |race: &dyn Fn(&World) -> Test| -> Test<_> {
        let w = World::new()?;
        bind(&w, Some(RENDER_PURPOSE), None)?;
        let leased = leased(&w)?.ok_or("a lease")?;
        let token = w.jobs.verify(&leased.lease)?;
        let job = token.job();
        let answer = (w.hold).racing(|| w.jobs.complete::<Render>(token, &OUT), || race(&w))?;
        assert_eq!(w.renderings()?, 0);
        Ok((
            answer.map(drop),
            w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        ))
    };
    let (revoked, status) = race(&|w| {
        let main = GrantTarget::Branch(MAIN);
        Ok(w.home
            .govern(|tx| tx.revoke(main, worth_query_host::grant_named(b"robot@main:reads")))
            .map(|_| ())?)
    })?;
    assert!(matches!(revoked, Err(Error::JobEnded)), "{revoked:?}");
    assert_eq!(status, JobStatus::RefusedAuthority { attempt: 1 });
    let (withdrawn, status) = race(&|w| {
        w.advance(Duration::from_secs(1))?;
        worth_query_ops::OpsHome::new(&w.home).drive_effects(&super::epochs::Confirms, 1)?;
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
    let key = [Value::Bytes(worth_value::RawBytes::try_new(vec![0; 32])?)];
    for who in [w.people.ana, w.people.robot, w.people.reader] {
        // Refused before the key is looked up, so alike for every job.
        let session = w.home.session(who)?;
        let refused = session.record::<JobRun>(&key);
        let refused = refused.map(|_| ());
        assert!(
            matches!(
                refused,
                Err(ref err) if err.code() == "HOST_ACCESS_DENIED"
            ),
            "{refused:?}"
        );
    }
    Ok(())
}
