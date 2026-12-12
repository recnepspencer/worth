use super::*;

#[test]
fn restore_through_reads_a_transient_blob_after_its_last_history_branch_is_deleted() {
    in_directory("transient-range", |path| {
        let mut archive = BackupArchive::create(path).unwrap();
        let mut plan = plan();
        plan.max_frames_per_range = 64;
        let source = Home::<Bank>::open(
            RamMedia::new(&RamDisk::new()),
            HomeConfig::new(HOME, clock(), CursorKey::new([7; 32])).recent_steps(1),
        )
        .unwrap()
        .0;
        let teller = member(&source, "teller", TELLER);
        let account = open_account(&teller, NORTH, open_hub(&teller), "ada").account;
        let storage = source.storage();
        let base = storage.start_archive(&mut archive, plan).unwrap();
        storage.activate_archive(&base).unwrap();
        let original = b"short lived collateral";
        let middle = attach(&teller, account, original);
        attach(&teller, account, b"replacement");
        act::<Teller, _>(&teller, |w| w.clear(account, Account::COLLATERAL)).unwrap();
        // Undo parks that future on a history branch. Diverge on MAIN,
        // then force the one-line retention policy to delete the old future.
        for _ in 0..3 {
            teller.history().undo().unwrap();
        }
        let old = teller.history().lines().unwrap()[0].line();
        act::<Teller, _>(&teller, |w| w.add(account, Account::BALANCE, 2)).unwrap();
        teller.history().undo().unwrap();
        assert!(teller.pin_branch(old).is_err());
        let tip = storage
            .archive_step(&mut archive, 64)
            .unwrap()
            .acknowledged
            .unwrap();
        let who = teller.principal();
        drop((teller, source));
        let limits = plan.request.limits;
        let coverage = archive.coverage(tip, limits).unwrap();
        let restore = |lsn| {
            let prefix = coverage.select(coverage.at_lsn(lsn).unwrap()).unwrap();
            Home::<Bank>::builder(RamMedia::new(&RamDisk::new()), config())
                .recovery_source(HOME, plan.request.deployment)
                .restore_through(prefix)
                .unwrap()
        };
        let (end, report) = restore(tip.through());
        assert_eq!(report.prefix.blobs, 0);
        end.close().unwrap();
        let (child, report) = restore(middle);
        assert_eq!(report.prefix.blobs, 1);
        let mut reader = child
            .inspect(who)
            .unwrap()
            .open_blob(account, Account::COLLATERAL)
            .unwrap()
            .unwrap();
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, original);
        drop(reader);
        child.close().unwrap();
        drop(coverage);
        let part = std::fs::read_dir(path)
            .unwrap()
            .map(|file| file.unwrap().path())
            .find(|p| {
                std::fs::read(p)
                    .is_ok_and(|body| body.windows(original.len()).any(|w| w == original))
            })
            .unwrap();
        let mut body = std::fs::read(&part).unwrap();
        let at = body
            .windows(original.len())
            .position(|w| w == original)
            .unwrap();
        body[at] ^= 1; // Damage only the transient attachment.
        std::fs::write(part, body).unwrap();
        assert!(archive.coverage(tip, limits).is_err());
    });
}

#[test]
fn recovery_peak_stays_within_one_batch_when_an_attachment_doubles() {
    let [one, two] = [64u8, 128].map(|chunks| {
        let mut peaks = [0; 3];
        in_directory("archive-batches", |path| {
            let mut dst = BackupArchive::create(path).unwrap();
            let source = home();
            let teller = member(&source, "teller", TELLER);
            let account = open_account(&teller, NORTH, open_hub(&teller), "ada").account;
            let mut content = Vec::new();
            for i in 0..chunks {
                content.extend(vec![i; 65536]);
            }
            attach(&teller, account, &content);
            let p = plan();
            let storage = source.storage();
            let base = storage.start_archive(&mut dst, p).unwrap();
            let initial = storage.activate_archive(&base).unwrap().acknowledged.unwrap();
            add(&teller, account, 1);
            let tip = storage
                .archive_step(&mut dst, 4)
                .unwrap()
                .acknowledged
                .unwrap();
            // Rotation must verify and reload in isolation before switching.
            let request = worth_query_host::BackupRequest { attempt: [92; 32], ..p.request };
            let rotated = allocation_counter::measure(|| {
                let (old, next) = storage.rotate_archive(&mut dst, request).unwrap();
                assert_eq!(old, tip);
                let status = storage.archive_status().unwrap().unwrap();
                assert_eq!(status.acknowledged.unwrap().base(), next.id);
                assert_eq!(status.last_drill, Some(tip.through()));
            }).bytes_max;
            drop((teller, source));
            let release = Home::<Bank>::builder(
                RamMedia::new(&RamDisk::new()),
                HomeConfig::new(HOME, clock(), CursorKey::new([7; 32])),
            )
            .installed_release(p.request.deployment)
            .unwrap();
            let recovered = allocation_counter::measure(|| {
                let covered = dst.coverage(tip, p.request.limits).unwrap();
                let selected = covered
                    .select(covered.at_lsn(tip.through()).unwrap())
                    .unwrap();
                assert_eq!(
                    selected.inspect(&release, p.request.limits).unwrap().blobs,
                    1
                );
                let (child, report) = Home::<Bank>::directory(
                    path.with_extension("child"),
                    DirectoryMode::CreateOnly,
                    config(),
                )
                .recovery_source(HOME, p.request.deployment)
                .restore_through(selected)
                .unwrap();
                assert_eq!(report.prefix.blobs, 1);
                child.close().unwrap();
            })
            .bytes_max;
            let frames = std::fs::read_dir(path).unwrap().map(|e| e.unwrap().path())
                .find(|p| p.to_string_lossy().ends_with("-frames")).unwrap();
            std::fs::write(frames, b"torn").unwrap();
            let damaged = allocation_counter::measure(|| {
                assert!(matches!(
                    dst.availability(tip, p.request.limits),
                    worth_query_host::ArchiveCoverage::Damaged { last_verified: Some(last), .. } if last == initial
                ));
            }).bytes_max;
            peaks = [rotated, recovered, damaged];
        });
        peaks
    });
    for ((a, b), operation) in one
        .into_iter()
        .zip(two)
        .zip(["rotate", "recover", "damage"])
    {
        assert!(
            a > 0 && b <= a + a / 10,
            "{operation} peak bytes {a} -> {b}"
        );
    }
}

#[test]
fn replay_spills_inside_a_range_and_restores_the_selected_commit() {
    in_directory("archive-long-range", |path| {
        let mut archive = BackupArchive::create(path).unwrap();
        let mut plan = plan();
        plan.max_frames_per_range = 96;
        let source = home();
        let teller = member(&source, "teller", TELLER);
        let account = open_account(&teller, NORTH, open_hub(&teller), "ada").account;
        let storage = source.storage();
        let base = storage.start_archive(&mut archive, plan).unwrap();
        storage.activate_archive(&base).unwrap();
        attach(&teller, account, b"first");
        for _ in 0..64 {
            add(&teller, account, 1);
        }
        let lsn = attach(&teller, account, b"at selection");
        let head = teller.pin().unwrap().commit();
        attach(&teller, account, b"later");
        let tip = storage
            .archive_step(&mut archive, 96)
            .unwrap()
            .acknowledged
            .unwrap();
        assert!(lsn < tip.through());
        drop((teller, source));
        let limits = plan.request.limits;
        let covered = archive.coverage(tip, limits).unwrap();
        let builder = Home::<Bank>::builder(RamMedia::new(&RamDisk::new()), config());
        let release = Home::<Bank>::builder(
            RamMedia::new(&RamDisk::new()),
            HomeConfig::new(HOME, clock(), CursorKey::new([7; 32])),
        )
        .installed_release(plan.request.deployment)
        .unwrap();
        let selected = covered.select(covered.at_lsn(lsn).unwrap()).unwrap();
        let report = selected.inspect(&release, limits).unwrap();
        assert_eq!(report.main_head, head);
        assert_eq!(report.applied, lsn - base.cut.through);
        let (child, restored) = builder
            .recovery_source(HOME, plan.request.deployment)
            .restore_through(selected)
            .unwrap();
        assert_eq!(restored.prefix, report);
        child.close().unwrap();
        let end = covered
            .select(covered.at_lsn(tip.through()).unwrap())
            .unwrap();
        assert_ne!(end.inspect(&release, limits).unwrap().main_head, head);
    });
}
