//! A staged job's result lands on its own intake branch and nowhere else:
//! `MAIN` holds none of it until a governed merge lands it, and the intake
//! is gone once it lands or is rejected.
use worth_jobs::{Error, IntakeDisposition, JobStatus};
use worth_query_host::{Run, Side, MAIN};

use super::staging_world::{Extract, Import, Staging, BULK, QUORATE};
use super::world::{Attach, Rendering, Test};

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
fn an_edit_racing_on_main_surfaces_as_a_field_conflict_and_lands_only_resolved() -> Test {
    let s = Staging::new()?;
    s.require_approval()?;
    let row = s.rendering(1)?;
    let lease = s.imported::<Import>(&[1])?.remove(0);
    let admitted = s.w.jobs.complete_job::<Import>(
        s.w.jobs.verify(&lease)?,
        &super::world::RenderOutput { pages: 7 },
        |d, out, _| Ok(d.set(row, Rendering::PAGES, out.pages)?),
    )?;
    let intake = admitted.intake.ok_or("staged")?;
    let ana = s.w.people.ana;
    s.session(ana)?
        .try_act::<Attach, _, Error>(Run::Fresh, ana, None, |d| {
            Ok(d.set(row, Rendering::PAGES, 3)?)
        })?
        .executed()?;
    let rev = s.session(s.rev)?;
    let review = rev.branches().review(intake)?;
    let [field] = review.field_conflicts() else {
        return Err("one field conflict".into());
    };
    assert_eq!((field.entity, field.field), (row.id(), "pages"));
    let lead = s.session(s.lead)?;
    let intakes = s.w.jobs.intakes();
    let unresolved = s.approve(intake)?;
    assert!(intakes
        .land(
            BULK,
            &lead,
            intakes.preview_land(&lead, intake)?,
            Some(&unresolved)
        )
        .is_err());
    assert_eq!((s.pages_on(MAIN)?, s.pages_on(intake)?), (vec![3], vec![7]));
    let mut plan = intakes.preview_land(&lead, intake)?;
    let [pages] = plan.field_conflicts() else {
        return Err("one field conflict".into());
    };
    plan.choose(&pages.clone(), Side::Source)?;
    let (resolved, _) = plan.refresh()?;
    let approval = rev.branches().approve(resolved.proposal())?;
    intakes.land(BULK, &lead, resolved, Some(&approval))?;
    assert_eq!(s.pages_on(MAIN)?, [7]);
    assert_eq!(s.open(BULK)?, []);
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
