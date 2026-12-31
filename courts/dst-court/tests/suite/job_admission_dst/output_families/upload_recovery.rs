use super::*;

#[test]
fn every_publication_cut_of_a_spilled_directory_recovers_complete_or_empty() -> Test {
    cuts(257, 256, false)
}

#[test]
fn live_and_pinned_parts_survive_segment_compaction_backup_and_archive_replay() -> Test {
    let case = Case::new(FaultPlan::none())?;
    let home = case.jobs.home();
    let storage = home.storage();
    let n = 40;
    let token = case.lease(n)?;
    let parts = case.upload(&token, n, 40)?;
    let parent = std::env::temp_dir().canonicalize()?;
    let dir = parent.join(format!("worth-family-archive-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let mut archive = BackupArchive::create(&dir)?;
    let limits = RecoveryLimits::default();
    let request = BackupRequest {
        attempt: [3; 32],
        deployment: [1; 32],
        limits,
    };
    let base = storage.start_archive(
        &mut archive,
        ArchivePlan {
            archive_id: [4; 32],
            request,
            hold_bytes_cap: 1 << 24,
            max_frames_per_range: 64,
        },
    )?;
    storage.activate_archive(&base)?;
    case.jobs.complete_with::<Solve>(token, &n, parts)?;
    let tip = storage
        .archive_step(&mut archive, 64)?
        .acknowledged
        .ok_or("no archived publication")?;
    storage.end_archive([4; 32], worth_query_host::ArchiveEnd::Drain)?;
    let pin = case.pin()?;
    // Seal a mostly dead segment containing the live family. Each temporary
    // upload has unique content so the deduplication index cannot hide it.
    let session = home.session(case.people.robot)?;
    for byte in 1..=5 {
        let mut writer = session.blobs().writer()?;
        let ticket = writer.lease();
        writer.push(&vec![byte; 48 << 10])?;
        writer.commit()?;
        session.blobs().abort_staged(ticket)?;
    }
    home.checkpoint()?;
    let report = storage.reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
    assert!(report.segments_compacted > 0, "{report:?}");
    verify(&pin, n)?;
    verify(&case.pin()?, n)?;
    let backup = storage.backup(
        &mut archive,
        BackupRequest {
            attempt: [5; 32],
            ..request
        },
    )?;
    drop(archive);
    let archive = BackupArchive::open(&dir)?;
    let coverage = archive.coverage(tip, limits)?;
    for (i, expected) in [(0, 0), (1, n), (2, n)] {
        let disk = RamDisk::new();
        let child = HomeId::from_bytes([90 + i; 16]);
        let builder = || {
            desk(RamMedia::new(&disk), config(child, &case.clock))
                .recovery_source(HOME, request.deployment)
        };
        let (restored, _) = if i == 2 {
            builder().restore_isolated(archive.verify(backup.id, limits)?)?
        } else {
            let point = coverage.at_lsn(if i == 0 {
                base.cut.through
            } else {
                tip.through()
            })?;
            builder().restore_through(coverage.select(point)?)?
        };
        verify(&restored.inspect(case.people.reader)?, expected)?;
        restored.close()?;
        disk.crash();
        let cold = builder().open_isolated()?;
        verify(&cold.inspect(case.people.reader)?, expected)?;
        cold.close()?;
    }
    drop(coverage);
    drop(archive);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn abandoned_uploads_are_collectable_after_refusal_expiry_or_cancellation() -> Test {
    for seed in 1..=18 {
        let mut rng = Rng::new(seed);
        let case = Case::new(FaultPlan::none())?;
        let count = 1 + rng.below(6) as u32;
        let lease = case.lease(count)?;
        let job = lease.job();
        let parts = case.upload(&lease, count, 1)?;
        case.clock
            .advance(Duration::from_micros(rng.below(1_000_000)))?;
        let storage = case.jobs.home().storage();
        storage.reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
        assert_eq!(storage.scrub_step(10)?.chunks_checked, u64::from(count));
        let mut worker = case
            .jobs
            .serve::<Solve>(case.jobs.home().worker(), |_| Ok(()))?
            .build()?;
        let ends = match seed % 3 {
            0 => {
                let g = case.jobs.home().governance();
                g.deactivate_principal(case.people.robot)?;
                Error::JobEnded
            }
            1 => {
                case.clock
                    .advance(Duration::from_secs(130 + rng.below(10)))?;
                worker.wake();
                worker.drain_due()?;
                Error::LeaseExpired
            }
            _ => {
                case.jobs.cancel(case.people.clerk, job)?;
                Error::JobEnded
            }
        };
        let refused = case.jobs.complete_with::<Solve>(lease, &count, parts);
        let refused = refused.expect_err("an abandoned attempt landed");
        assert_eq!(refused.to_string(), ends.to_string(), "seed {seed}");
        storage.reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
        assert_eq!(storage.scrub_step(10)?.chunks_checked, 0, "seed {seed}");
        verify(&case.pin()?, 0)?;
    }
    Ok(())
}
