//! What an attempt uploaded, from its ticket to the answer that keeps it or
//! the sweep that takes it.
use super::output_families::{solved, Field, ImportField, Tile};
use super::staging_world::Staging;
use super::worker_control::{pack_of, Export, SMALLEST};
use super::world::{Quote, Test, SCOPE};
use worth_jobs::{Error, JobStatus, Parts, ReadPin, SignedJobLease};
use worth_query_decl::InlineBytes;
use worth_query_host::SnapshotRead;
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::ReclaimLimits;

/// One leased export asking for the tile `1` alone.
fn one_tile(s: &Staging) -> Test<SignedJobLease> {
    let quote = Quote {
        wanted: vec![1].into(),
        ..Quote::of(1)
    };
    Ok(s.attempted::<Export>([quote], s.w.workload(), 3)?.remove(0))
}

/// A pack of the tile `1` holding `byte`.
fn tile(byte: u8) -> Test<Vec<u8>> {
    Ok(Parts::<Field>::pack(&[(1, InlineBytes::new([byte])?)])?)
}

fn swept(s: &Staging) -> Test<u64> {
    let storage = &s.w.home;
    Ok(worth_query_ops::OpsHome::new(storage)
        .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?
        .chunks_removed)
}

#[test]
fn a_completion_leaves_no_upload_out_and_a_cancelled_attempt_keeps_none() -> Test {
    let s = Staging::new()?;
    let lease = one_tile(&s)?;
    let jobs = &s.w.jobs;
    let token = jobs.verify(&lease)?;
    let job = token.job();
    let (kept, _) = jobs.upload::<Export>(&token, &tile(1)?)?;
    for spare in 2..=16 {
        jobs.upload::<Export>(&token, &pack_of(u64::from(spare), spare, SMALLEST)?)?;
    }
    let short = jobs.complete_with::<Export>(token, &true, Parts::new(vec![kept]));
    assert!(matches!(short, Err(Error::PartsMismatch)), "{short:?}");
    assert_eq!(swept(&s)?, 0, "a live attempt holds every upload");
    jobs.cancel(s.w.people.ana, job)?;
    assert_eq!(swept(&s)?, 16);
    assert!(solved(&s.session(s.w.people.reader)?)?.is_empty());
    Ok(())
}

#[test]
fn cancelling_while_the_answer_is_checked_fences_publication() -> Test {
    let s = Staging::new()?;
    let lease = one_tile(&s)?;
    let jobs = &s.w.jobs;
    let token = jobs.verify(&lease)?;
    let job = token.job();
    let (blob, _) = jobs.upload::<Export>(&token, &tile(7)?)?;
    let result = s.w.hold.racing(
        || jobs.complete_with::<Export>(token, &true, Parts::new(vec![blob])),
        || Ok(jobs.cancel(s.w.people.ana, job).map(drop)?),
    )?;
    assert!(matches!(result, Err(Error::JobEnded)), "{result:?}");
    assert_eq!(s.status(job)?, JobStatus::Cancelling { attempt: 1 });
    assert_eq!(swept(&s)?, 1);
    Ok(())
}

#[test]
fn quarantined_parts_open_on_the_intake_alone() -> Test {
    let s = Staging::new()?;
    let lease = s.imported::<ImportField>(&[1])?.remove(0);
    let token = s.w.jobs.verify(&lease)?;
    let pack = Parts::<Field>::pack(&[
        (1, InlineBytes::new(b"reviewed")?),
        (2, InlineBytes::new(b"as well")?),
    ])?;
    let (blob, _) = s.w.jobs.upload::<ImportField>(&token, &pack)?;
    let receipt =
        s.w.jobs
            .complete_with::<ImportField>(token, &true, Parts::new(vec![blob]))?;
    let origin = s.session(s.w.people.reader)?;
    let intake = s.session(s.w.people.reader)?;
    intake
        .branches()
        .switch(receipt.intake.ok_or("no intake")?)?;
    let [field] = solved(&intake)?[..] else {
        return Err("one solved field".into());
    };
    assert!(origin.pin()?.part::<Tile>(field, 1).is_err());
    let tile = intake.pin()?.part::<Tile>(field, 1)?;
    assert_eq!(tile.as_bytes(), b"reviewed");
    Ok(())
}

#[test]
fn count_and_byte_budgets_refuse_before_allocating_another_chunk() -> Test {
    let s = Staging::new()?;
    let leases = s.leases::<Export>(&[1, 2], s.w.workload())?;
    let jobs = &s.w.jobs;
    for (lease, (count, size)) in leases.iter().zip([(256, SMALLEST), (2, 2 << 20)]) {
        let token = jobs.verify(lease)?;
        for byte in (0..=255).take(count) {
            jobs.upload::<Export>(&token, &pack_of(u64::from(byte), byte, size)?)?;
        }
        let over = jobs.upload::<Export>(&token, &pack_of(300, 1, SMALLEST)?);
        assert!(matches!(over, Err(Error::BodyTooLarge)), "{over:?}");
        jobs.cancel(s.w.people.ana, token.job())?;
        assert!(swept(&s)? >= u64::try_from(count)?);
        assert_eq!(
            worth_query_ops::OpsHome::new(&s.w.home)
                .scrub_step(1)?
                .chunks_checked,
            0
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
    jobs.upload::<Export>(&token, &pack_of(1, 0, (4 << 20) - SMALLEST)?)?;
    let gate = std::sync::Barrier::new(2);
    let send = |byte| {
        gate.wait();
        let pack = worth_jobs::pack_v1(&[(u64::from(byte), &[byte])])?;
        jobs.upload::<Export>(&token, &pack).map(drop)
    };
    let (first, second) = std::thread::scope(|scope| {
        let other = scope.spawn(|| send(2));
        (send(3), other.join())
    });
    let second = second.map_err(|_| "upload thread failed")?;
    assert!(matches!(
        (first, second),
        (Ok(()), Err(Error::BodyTooLarge)) | (Err(Error::BodyTooLarge), Ok(()))
    ));
    jobs.cancel(s.w.people.ana, token.job())?;
    let storage = &s.w.home;
    worth_query_ops::OpsHome::new(storage).reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
    assert_eq!(
        worth_query_ops::OpsHome::new(storage)
            .scrub_step(1)?
            .chunks_checked,
        0
    );
    Ok(())
}

#[derive(worth_query_decl::WorthEntity)]
#[worth(name = "desk.worker", principal)]
pub struct Worker {
    pub active: bool,
}

#[test]
fn a_part_is_disclosed_only_to_a_reader_of_everything_the_question_read() -> Test {
    use worth_query_decl::{Ability, Rights};
    use worth_query_host::{Grant, GrantTarget};
    let s = Staging::new()?;
    let lease = one_tile(&s)?;
    let jobs = &s.w.jobs;
    let token = jobs.verify(&lease)?;
    let (blob, _) = jobs.upload::<Export>(&token, &tile(7)?)?;
    jobs.complete_with::<Export>(token, &true, Parts::new(vec![blob]))?;
    let reader = s.w.people.reader;
    let session = s.session(reader)?;
    let [field] = solved(&session)?[..] else {
        return Err("one solved field".into());
    };
    let part = session.pin()?.part_ref::<Tile>(field, 1)?;
    assert_eq!(session.pin()?.part::<Tile>(field, 1)?.as_bytes(), [7]);

    // No grant names the answer or its part: the quote alone opens them.
    for row in [field.id(), part.id()] {
        let named = Grant::allow(
            worth_query_host::grant_named(b"named"),
            reader,
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(row),
        );
        assert!(s.w.home.govern(|tx| tx.grant(&named)).is_err());
    }
    s.w.home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(SCOPE),
            worth_query_host::grant_named(b"reader"),
        )
    })?;
    let partial = s.session(reader)?.pin()?;
    assert!(!partial.exists(field)?);
    assert!(!partial.exists(part)?);
    assert!(partial.part::<Tile>(field, 1).is_err());
    Ok(())
}
