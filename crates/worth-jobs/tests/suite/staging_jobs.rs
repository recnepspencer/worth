//! A staged job's result lands on its own intake branch and nowhere else:
//! `MAIN` holds none of it until a governed merge lands it, and the intake
//! is gone once it lands or is rejected.
use worth_jobs::{Error, IntakeDisposition, JobAuthority, JobOptions, JobStatus};
use worth_query_host::{Run, MAIN};

use super::staging_world::{Extract, Import, Staging, BULK, QUORATE};
use super::world::{quoted, Quote, Render, Rendering, Request, Test, LEASE};

#[test]
fn a_staged_result_lands_on_its_own_intake_and_main_stays_untouched() -> Test {
    let s = Staging::new()?;
    s.require_approval()?;
    let lease = s.imported::<Extract>(&[1])?.remove(0);
    let job = s.job(&lease)?;
    let admitted = s.complete::<Extract>(&lease, 4)?;
    let intake = admitted.intake.ok_or("a staged result names its intake")?;
    assert!(admitted.stamp.is_some());
    assert_eq!(s.open(QUORATE)?, [intake]);
    assert_eq!(s.pages_on(intake)?, [4]);
    assert_eq!(s.pages_on(MAIN)?, Vec::<u32>::new());
    let status = JobStatus::Quarantined {
        attempt: 1,
        branch: intake,
    };
    assert_eq!(s.status(job)?, status);
    let replayed = s.complete::<Extract>(&lease, 4)?;
    assert_eq!((replayed.stamp, replayed.intake), (None, Some(intake)));
    assert!(matches!(
        s.complete::<Extract>(&lease, 5),
        Err(Error::JobEnded)
    ));
    assert_eq!(
        s.open(QUORATE)?,
        [intake],
        "no other result opened an intake"
    );
    assert_eq!(s.pages_on(intake)?, [4]);
    Ok(())
}

#[test]
fn landing_needs_another_principals_approval_then_deletes_the_intake() -> Test {
    let s = Staging::new()?;
    s.require_approval()?;
    let lease = s.imported::<Extract>(&[1])?.remove(0);
    let intake = s.complete::<Extract>(&lease, 4)?.intake.ok_or("staged")?;
    let lead = s.session(s.lead)?;
    let intakes = s.w.jobs.intakes();
    let unapproved = intakes.land(QUORATE, &lead, intakes.preview_land(&lead, intake)?, None);
    assert!(matches!(unapproved, Err(Error::QuorumRequired)));
    // Around the helper, `MAIN`'s protection refuses it at the fence.
    assert!(lead.branches().merge_branch(intake, None, None).is_err());
    assert_eq!(s.pages_on(MAIN)?, Vec::<u32>::new());
    let approval = s.approve(intake)?;
    let receipt = intakes.land(
        QUORATE,
        &lead,
        intakes.preview_land(&lead, intake)?,
        Some(&approval),
    )?;
    let merge_commit = receipt.commit().ok_or("merge commit")?;
    assert_eq!(s.pages_on(MAIN)?, [4]);
    assert_eq!(s.open(QUORATE)?, []);
    assert_eq!(s.grants_on(s.importer, intake)?, 0);
    assert!(
        lead.branches().switch(intake).is_err(),
        "the intake is gone"
    );
    assert_eq!(
        s.status(s.job(&lease)?)?,
        JobStatus::IntakeSettled {
            attempt: 1,
            disposition: IntakeDisposition::Landed {
                intake_id: intake,
                merge_commit,
            },
        }
    );
    // The worker's retry of the landed result still answers its intake.
    let replayed = s.complete::<Extract>(&lease, 4)?;
    assert_eq!((replayed.stamp, replayed.intake), (None, Some(intake)));
    Ok(())
}

#[test]
fn a_rejected_intake_is_deleted_and_main_never_sees_it() -> Test {
    let s = Staging::new()?;
    s.require_approval()?;
    let lease = s.imported::<Extract>(&[1])?.remove(0);
    let job = s.job(&lease)?;
    let intake = s.complete::<Extract>(&lease, 4)?.intake.ok_or("staged")?;
    let rev = s.session(s.rev)?;
    let intakes = s.w.jobs.intakes();
    assert!(
        intakes.reject(QUORATE, &rev, intake).is_err(),
        "rev holds no delete"
    );
    let lead = s.session(s.lead)?;
    let review = intakes.preview_land(&lead, intake)?;
    intakes.reject(QUORATE, &lead, intake)?;
    assert_eq!(s.open(QUORATE)?, []);
    assert_eq!(s.pages_on(MAIN)?, Vec::<u32>::new());
    assert_eq!(s.grants_on(s.importer, intake)?, 0);
    let gone = intakes.land(BULK, &lead, review, None);
    assert!(matches!(gone, Err(Error::UnknownIntake)));
    assert_eq!(
        s.status(job)?,
        JobStatus::IntakeSettled {
            attempt: 1,
            disposition: IntakeDisposition::Rejected { intake_id: intake },
        }
    );
    Ok(())
}

#[test]
fn an_intake_whose_question_was_answered_meanwhile_never_replaces_the_answer() -> Test {
    let s = Staging::new()?;
    let ana = s.session(s.w.people.ana)?;
    let quote = quoted(&ana, Quote::of(1))?;
    let options = |agent| JobOptions {
        authority: JobAuthority::Workload(agent),
        timeout: LEASE,
        max_attempts: 3,
    };
    // One question, sent to a quarantined importer and to a trusted renderer.
    let (staged, _direct) = ana
        .try_act::<_, _, Error>(Run::fresh(quote, Request {}), |d, _| {
            let asked = d.request_answer::<Rendering>(quote)?;
            Ok((
                s.w.jobs
                    .dispatch::<Import>(d, &asked, options(s.importer))?,
                s.w.jobs
                    .dispatch::<Render>(d, &asked, options(s.w.people.robot))?,
            ))
        })?
        .executed()?
        .0;
    let (imports, imported) = std::sync::mpsc::channel();
    let (renders, rendered) = std::sync::mpsc::channel();
    let worker = s.w.jobs.serve::<Import>(
        worth_query_ops::HomeWorkerBuilder::new(&s.w.home),
        move |leased| imports.send(leased.lease).map_err(|_| Error::InvalidConfig),
    )?;
    let worker = s.w.jobs.serve::<Render>(worker, move |leased| {
        renders.send(leased.lease).map_err(|_| Error::InvalidConfig)
    })?;
    worker.build()?.drain_due()?;
    let intake = s.complete::<Import>(&imported.try_recv()?, 7)?.intake;
    let intake = intake.ok_or("staged")?;
    let lead = s.session(s.lead)?;
    let intakes = s.w.jobs.intakes();
    s.complete::<Render>(&rendered.try_recv()?, 3)?;
    let review = intakes.preview_land(&lead, intake)?;
    assert!(intakes.land(BULK, &lead, review, None).is_err());
    assert_eq!((s.pages_on(MAIN)?, s.pages_on(intake)?), (vec![3], vec![7]));
    assert!(matches!(s.status(staged)?, JobStatus::Quarantined { .. }));
    intakes.reject(BULK, &lead, intake)?;
    assert_eq!(s.open(BULK)?, []);
    assert_eq!(s.pages_on(MAIN)?, [3]);
    Ok(())
}

#[test]
fn a_flood_of_intakes_backpressures_at_the_cap_and_each_landing_frees_a_slot() -> Test {
    let s = Staging::new()?;
    let quotes: Vec<u64> = (1..=100).collect();
    let leases = s.imported::<Import>(&quotes)?;
    let mut waiting = Vec::new();
    for lease in leases {
        match s.complete::<Import>(&lease, 1) {
            Ok(admitted) => assert!(admitted.intake.is_some()),
            Err(Error::StagingFull) => waiting.push(lease),
            Err(other) => return Err(other.into()),
        }
    }
    assert_eq!((s.open(BULK)?.len(), waiting.len()), (8, 92));
    let all = s.session(s.lead)?.branches().list("")?;
    assert_eq!(all.len(), 8, "the eight intakes are every named branch");
    for lease in &waiting {
        assert!(matches!(
            s.status(s.job(lease)?)?,
            JobStatus::Running { .. }
        ));
    }
    let lead = s.session(s.lead)?;
    let intakes = s.w.jobs.intakes();
    let open = s.open(BULK)?;
    let [first, second, ..] = open[..] else {
        return Err("eight intakes".into());
    };
    intakes.reject(BULK, &lead, first)?;
    let next = waiting.remove(0);
    assert!(s.complete::<Import>(&next, 1)?.intake.is_some());
    assert!(matches!(
        s.complete::<Import>(waiting.first().ok_or("waiting")?, 1),
        Err(Error::StagingFull)
    ));
    intakes.land(BULK, &lead, intakes.preview_land(&lead, second)?, None)?;
    let next = waiting.remove(0);
    assert!(s.complete::<Import>(&next, 1)?.intake.is_some());
    assert_eq!(s.open(BULK)?.len(), 8);
    assert_eq!(s.pages_on(MAIN)?, [1]);
    Ok(())
}
