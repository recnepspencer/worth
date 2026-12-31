use super::*;
use worth_query_host::SnapshotRead;

#[test]
fn restore_through_reads_a_transient_blob_after_its_last_history_branch_is_deleted() {
    in_directory("transient-range", |path| {
        let mut archive = BackupArchive::create(path).unwrap();
        let mut plan = plan();
        plan.max_frames_per_range = 64;
        let source = super::super::program::pricing(worth_query_open::HomeBuilder::<Bank>::new(
            RamMedia::new(&RamDisk::new()),
            HomeConfig::new(HOME, clock(), CursorKey::new([7; 32])).delivery(
                worth_query_open::DeliveryPolicy {
                    recent_steps: 1,
                    ..Default::default()
                },
            ),
        ))
        .provide(BankHooks::default())
        .open()
        .unwrap()
        .0;
        let teller = member(&source, "teller", TELLER);
        let account = open_account(&teller, NORTH, open_hub(&teller), "ada").account;
        let storage = &source;
        let base = worth_query_ops::OpsHome::new(storage)
            .start_archive(&mut archive, plan)
            .unwrap();
        worth_query_ops::OpsHome::new(storage)
            .activate_archive(&base)
            .unwrap();
        let original = b"short lived collateral";
        let middle = attach(&teller, account, original);
        attach(&teller, account, b"replacement");
        act_teller(&teller, [BankOp::ClearAccountCollateral { account }]).unwrap();
        // Undo parks that future on a history branch. Diverge on MAIN,
        // then force the one-line retention policy to delete the old future.
        for _ in 0..3 {
            teller
                .history()
                .undo(&teller.branch_head().unwrap())
                .unwrap();
        }
        let old = teller.history().lines().unwrap()[0].line();
        act_teller(&teller, [BankOp::AddAccountBalance { account, delta: 2 }]).unwrap();
        teller
            .history()
            .undo(&teller.branch_head().unwrap())
            .unwrap();
        assert!(teller
            .pin_at(worth_query_host::PinTarget::Branch(old))
            .is_err());
        let tip = worth_query_ops::OpsHome::new(storage)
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
            super::super::program::pricing(worth_query_open::HomeBuilder::<Bank>::new(
                RamMedia::new(&RamDisk::new()),
                config(),
            ))
            .provide(BankHooks::default())
            .recovery_source(worth_query_open::RecoveryOptions::new(
                HOME,
                plan.request.deployment,
            ))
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
            .find(|p| std::fs::read(p).is_ok_and(|body| body == original))
            .unwrap();
        std::fs::remove_file(part).unwrap();
        assert!(archive.coverage(tip, limits).is_err());
    });
}
