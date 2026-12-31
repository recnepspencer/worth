use super::*;

#[test]
fn every_upload_cut_recovers_empty_and_collects_orphans() -> Test {
    cuts(3, 3, true)
}

#[test]
fn every_publication_cut_recovers_every_pack_or_none_and_collects_orphans() -> Test {
    cuts(40, 1, false)
}

#[test]
fn every_publication_cut_of_a_spilled_directory_recovers_complete_or_empty() -> Test {
    cuts(257, 256, false)
}

/// Loses power at every storage mutation of the upload of `n` parts, or of
/// their publication, before it, after it and halfway through it.
fn cuts(n: u32, per_pack: usize, uploading: bool) -> Test {
    let baseline = Case::new(FaultPlan::none())?;
    let token = baseline.lease(n)?;
    let start = baseline.mutations();
    let parts = baseline.upload(&token, n, per_pack)?;
    let staged = baseline.mutations();
    baseline.jobs.complete_with::<Solve>(token, &n, parts)?;
    let (before, after) = if uploading {
        (start, staged)
    } else {
        (staged, baseline.mutations())
    };
    assert!(after > before);
    drop(baseline);
    let mut outcomes = [0; 2];
    for cut in before + 1..=after {
        for fault in [
            FaultEffect::CrashBefore,
            FaultEffect::CrashAfter,
            FaultEffect::TornWrite { keep: 31 },
        ] {
            let case = Case::new(FaultPlan::crash_at_mutation(cut, fault))?;
            let token = case.lease(n)?;
            let job = token.job();
            if uploading {
                assert_eq!(case.mutations(), before);
                drop(case.upload(&token, n, per_pack));
            } else {
                let parts = case.upload(&token, n, per_pack)?;
                assert_eq!(case.mutations(), before);
                drop(case.jobs.complete_with::<Solve>(token, &n, parts));
            }
            assert_eq!(case.disk.crashes(), 1, "cut {cut}, {fault:?}");
            let case = case.reopen()?;
            let viewer = case.jobs.home().session(case.people.clerk)?;
            let landed = matches!(case.jobs.status(&viewer, job)?, JobStatus::Completed { .. });
            outcomes[usize::from(landed)] += 1;
            let expected = if landed { n } else { 0 };
            verify(&case.pin()?, expected)?;
            case.clock.advance(Duration::from_secs(86401))?;
            let storage = &case.jobs.home();
            // Home expires custody in bounded batches. The ordinary effect
            // probe then fences the expired attempt and clears its spilled
            // upload directory, which is a live record until that fence.
            for _ in 0..=n {
                if !worth_query_ops::OpsHome::new(storage)
                    .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?
                    .more_remaining
                {
                    break;
                }
            }
            if !landed {
                case.jobs
                    .serve::<Solve>(
                        worth_query_ops::HomeWorkerBuilder::new(case.jobs.home()),
                        |_| Ok(()),
                    )?
                    .build()?
                    .drain_due()?;
                worth_query_ops::OpsHome::new(storage)
                    .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
            }
            let scrub = worth_query_ops::OpsHome::new(storage).scrub_step(512)?;
            assert!(scrub.completed_pass && scrub.corrupt_chunks.is_empty());
            assert_eq!(
                scrub.chunks_checked,
                u64::from(expected),
                "cut {cut}, {fault:?}"
            );
            if landed {
                let pin = case.pin()?;
                let (id, _) = mesh(&pin)?.ok_or("no mesh landed")?;
                let reads = worth_query_ops::OpsHome::new(storage).blob_reads();
                assert_eq!(
                    pin.part::<Block>(id, ((n - 1) / 8, (n - 1) % 8))?,
                    u64::from(n) + 99
                );
                assert_eq!(
                    worth_query_ops::OpsHome::new(storage).blob_reads() - reads,
                    1
                );
            }
        }
    }
    eprintln!(
        "{n} parts, {} mutations, empty {}, complete {}",
        after - before,
        outcomes[0],
        outcomes[1]
    );
    assert!(outcomes[0] > 0);
    assert_eq!(outcomes[1] == 0, uploading);
    Ok(())
}

#[test]
fn live_and_pinned_parts_survive_segment_compaction_backup_and_archive_replay() -> Test {
    let case = Case::new(FaultPlan::none())?;
    let home = case.jobs.home();
    let storage = &home;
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
    let base = worth_query_ops::OpsHome::new(storage).start_archive(
        &mut archive,
        ArchivePlan {
            archive_id: [4; 32],
            request,
            hold_bytes_cap: 1 << 24,
            max_frames_per_range: 64,
        },
    )?;
    worth_query_ops::OpsHome::new(storage).activate_archive(&base)?;
    case.jobs.complete_with::<Solve>(token, &n, parts)?;
    let tip = worth_query_ops::OpsHome::new(storage)
        .archive_step(&mut archive, 64)?
        .acknowledged
        .ok_or("no archived publication")?;
    worth_query_ops::OpsHome::new(storage)
        .end_archive([4; 32], worth_query_ops::ArchiveEnd::Drain)?;
    let pin = case.pin()?;
    // Seal a mostly dead segment containing the live family. Each temporary
    // upload has unique content so the deduplication index cannot hide it.
    let session = home.session(case.people.robot)?;
    for byte in 1..=5 {
        let mut writer = session.upload_blob()?;
        writer.push(&vec![byte; 48 << 10])?;
        let ticket = writer.commit()?;
        worth_query_host::BlobUpload::abort_staged(&session, ticket)?;
    }
    worth_query_ops::OpsHome::new(home).checkpoint()?;
    let report =
        worth_query_ops::OpsHome::new(storage).reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
    assert!(report.segments_compacted > 0, "{report:?}");
    verify(&pin, n)?;
    verify(&case.pin()?, n)?;
    let backup = worth_query_ops::OpsHome::new(storage).backup(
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
            desk(RamMedia::new(&disk), config(child, &case.clock)).recovery_source(
                worth_query_open::RecoveryOptions::new(HOME, request.deployment),
            )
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
        let storage = &case.jobs.home();
        worth_query_ops::OpsHome::new(storage).reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
        assert_eq!(
            worth_query_ops::OpsHome::new(storage)
                .scrub_step(10)?
                .chunks_checked,
            u64::from(count)
        );
        let mut worker = case
            .jobs
            .serve::<Solve>(
                worth_query_ops::HomeWorkerBuilder::new(case.jobs.home()),
                |_| Ok(()),
            )?
            .build()?;
        let ends = match seed % 3 {
            0 => {
                let g = worth_query_ops::OpsHome::new(case.jobs.home()).governance();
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
        worth_query_ops::OpsHome::new(storage).reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
        assert_eq!(
            worth_query_ops::OpsHome::new(storage)
                .scrub_step(10)?
                .chunks_checked,
            0,
            "seed {seed}"
        );
        verify(&case.pin()?, 0)?;
    }
    Ok(())
}
