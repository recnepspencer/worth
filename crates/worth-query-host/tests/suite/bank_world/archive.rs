use super::super::{
    directory_open::in_directory,
    effects_and_schedules::intent,
    fixture::{grant, HOME},
};
use super::pocket_totals::{add, allocation};
use super::program::{
    diverge, member, merge, open_account, open_hub, Account, Bank, Reserve, CLERK, NORTH, TELLER,
};
use std::{
    fs,
    path::Path,
    process::Command,
    sync::{
        atomic::{AtomicI64, AtomicUsize, Ordering},
        Arc,
    },
};
use worth_query_host::{
    Ability, Acted, ArchiveEnd, ArchivePlan, ArchiveState, BackupArchive, BackupRequest, Clock,
    CommitId, CursorKey, DirectoryMode, Dispatch, DriverOutcome, EffectDriver, EffectIntent, Error,
    GrantTarget, Home, HomeConfig, Probe, RangeReceipt, ReconcileOutcome, RecoveryLimits,
    Resolutions, Run, RunKey, Timestamp, MAIN,
};
use worth_value::MonotonicInstant;

struct Wall(AtomicI64);
impl Clock for Wall {
    fn monotonic(&self) -> MonotonicInstant {
        MonotonicInstant::from_nanos(0)
    }
    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        Ok(Timestamp::from_unix_micros(self.0.load(Ordering::SeqCst)))
    }
}
struct Provider(AtomicUsize);
impl EffectDriver for Provider {
    fn dispatch(&self, _: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        self.0.fetch_add(1, Ordering::SeqCst);
        DriverOutcome::Completed
    }
    fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
        panic!("no reconciliation")
    }
}

fn config(wall: Arc<Wall>) -> HomeConfig {
    HomeConfig::new(HOME, wall, CursorKey::new([7; 32]))
}
fn plan() -> ArchivePlan {
    ArchivePlan {
        archive_id: [12; 32],
        request: BackupRequest {
            attempt: [2; 32],
            deployment: [3; 32],
            limits: RecoveryLimits::default(),
        },
        hold_bytes_cap: 1 << 24,
        max_frames_per_range: 4,
    }
}

fn inspect(path: &Path, lsn: u64, head: CommitId, stage: &str) {
    let limits = RecoveryLimits::default();
    let tip = RangeReceipt::from_bytes(&fs::read(path.with_extension("tip")).unwrap()).unwrap();
    let dst = BackupArchive::open(path).unwrap();
    let coverage = dst.coverage(tip, limits).unwrap();
    let point = coverage.at_lsn(lsn).unwrap();
    let verified = coverage.select(point).unwrap();
    let builder = Home::<Bank>::directory(
        path.with_extension("absent"),
        DirectoryMode::ExistingOnly,
        config(Arc::new(Wall(AtomicI64::new(0)))),
    );
    let wrong = builder.installed_release([4; 32]).unwrap();
    assert!(verified.inspect(&wrong, limits).is_err());
    let release = builder.installed_release([3; 32]).unwrap();
    let report = verified.inspect(&release, limits).unwrap();
    assert_eq!(report.point, point);
    assert_eq!(
        report.applied,
        lsn - dst
            .verify(tip.base(), limits)
            .unwrap()
            .inspect(&release, limits)
            .unwrap()
            .cut
            .through
    );
    assert_eq!(report.keyed_watermark, None);
    assert_eq!(report.main_head, head);
    // Undo retains a separate history line after the named fork is gone.
    assert_eq!(report.branches, if stage == "base" { 1 } else { 2 });
    assert_eq!(
        report.keyed_receipts,
        u64::from(matches!(stage, "wrong" | "tip"))
    );
    assert_eq!(report.effects.pending, u64::from(stage == "wrong"));
    assert_eq!(report.effects.completed, u64::from(stage == "tip"));
    assert_eq!(
        report.authority_floor,
        if stage == "base" {
            100
        } else if stage == "before" {
            110
        } else {
            130
        }
    );
    assert_eq!(point.epoch().is_none(), stage == "base");
    assert!(report.unknown_later_provider_history);
    assert_eq!(
        report.applied,
        lsn - coverage
            .at_high_water(Timestamp::from_unix_micros(100))
            .unwrap()
            .first_lsn
    );
}

#[test]
fn bank_archive_selects_exact_authority_history_and_effect_boundary() {
    const CHILD: &str = "WORTH_ARCHIVE_INSPECT";
    if let Some(path) = std::env::var_os(CHILD) {
        let head = CommitId::from_bytes(
            fs::read(Path::new(&path).with_extension("head"))
                .unwrap()
                .try_into()
                .unwrap(),
        );
        inspect(
            Path::new(&path),
            std::env::var("WORTH_POINT").unwrap().parse().unwrap(),
            head,
            &std::env::var("WORTH_STAGE").unwrap(),
        );
        return;
    }
    in_directory("archive-bank", |source| {
        let wall = Arc::new(Wall(AtomicI64::new(100)));
        let (home, _) =
            Home::<Bank>::directory(source, DirectoryMode::CreateOnly, config(wall.clone()))
                .open()
                .unwrap();
        let teller = member(&home, "teller", TELLER);
        let _clerk = member(&home, "clerk", CLERK);
        let hub = open_hub(&teller);
        let owner = open_account(&teller, NORTH, hub, "ada").account;
        let other = open_account(&teller, NORTH, hub, "bea").account;
        add(&teller, owner, 100);
        let path = source.with_extension("archive");
        fs::create_dir(&path).unwrap();
        let mut dst = BackupArchive::create(&path).unwrap();
        let storage = home.storage();
        let base = storage.start_archive(&mut dst, plan()).unwrap();
        assert_eq!(
            storage.archive_status().unwrap().unwrap().state,
            ArchiveState::Starting
        );
        assert!(matches!(
            storage.archive_step(&mut dst, 1),
            Err(Error::ArchiveState)
        ));
        assert!(storage.start_archive(&mut dst, plan()).is_err());
        assert!(matches!(home.checkpoint(), Err(Error::ArchiveBehind)));
        storage.activate_archive(&base).unwrap();
        wall.0.store(110, Ordering::SeqCst);
        let g = home.governance();
        g.revoke(GrantTarget::Scope(NORTH), g.grant_id(b"clerk@10"))
            .unwrap();
        wall.0.store(90, Ordering::SeqCst);
        let (fork, _) = diverge(
            &teller,
            |w| w.add(owner, Account::BALANCE, 10),
            |w| w.add(owner, Account::BALANCE, 20),
        );
        merge(&teller, fork, &Resolutions::new());
        let merged = teller.pin().unwrap().commit();
        assert_eq!(
            teller.commit_info(merged).unwrap().unwrap().parents().len(),
            2
        );
        teller.branches().switch(fork).unwrap();
        add(&teller, owner, 5);
        let pick = teller.pin().unwrap().commit();
        teller.branches().switch(MAIN).unwrap();
        teller.branches().cherry_pick(pick).unwrap();
        let before = teller.pin().unwrap().commit();
        teller.history().undo().unwrap();
        assert_eq!(teller.pin().unwrap().commit(), merged);
        teller.history().redo().unwrap();
        assert_eq!(teller.pin().unwrap().commit(), before);
        grant(
            &home,
            ("delete", teller.principal()),
            &[Ability::Delete],
            GrantTarget::Branch(fork),
        );
        teller.branches().delete("fork").unwrap();
        wall.0.store(130, Ordering::SeqCst);
        let run = Run::Keyed {
            key: RunKey::unbounded([9; 32]),
            request: [11; 32],
        };
        let (_, wrong) = teller
            .act::<Reserve, _>(run, owner.id(), None, |w| {
                w.insert(allocation(owner, 7, -60))?;
                w.insert(allocation(other, 7, 60))?;
                w.send_effect(intent(60))
            })
            .and_then(Acted::executed)
            .unwrap();
        let after = teller.pin().unwrap().commit();
        let driver = Provider(AtomicUsize::new(0));
        assert_eq!(
            home.effects().drive_effects(&driver, 1).unwrap().dispatched,
            1
        );
        let mut tip = storage
            .archive_step(&mut dst, 4)
            .unwrap()
            .acknowledged
            .unwrap();
        while tip.through() < wrong.lsn() + 2 {
            let next = storage
                .archive_step(&mut dst, 4)
                .unwrap()
                .acknowledged
                .unwrap();
            assert!(next.through() > tip.through());
            tip = next;
        }
        let limits = RecoveryLimits::default();
        let chain = dst.coverage(tip, limits).unwrap();
        let tie = chain
            .at_high_water(Timestamp::from_unix_micros(120))
            .unwrap();
        assert_eq!(
            (tie.first_lsn, tie.last_lsn),
            (base.cut.through + 1, wrong.lsn() - 1)
        );
        assert_eq!(tie.next, Some(Timestamp::from_unix_micros(130)));
        for outside in [99, 131] {
            assert!(matches!(
                chain.at_high_water(Timestamp::from_unix_micros(outside)),
                Err(Error::OutsideCoverage)
            ));
        }
        assert!(chain.at_lsn(tip.through() + 1).is_err());
        assert_eq!(
            storage.activate_archive(&base).unwrap().acknowledged,
            Some(tip)
        );
        storage
            .end_archive(plan().archive_id, ArchiveEnd::Drain)
            .unwrap();
        fs::write(path.with_extension("tip"), tip.to_bytes()).unwrap();
        drop(chain);
        drop(dst);
        for (stage, lsn, head) in [
            ("base", base.cut.through, base.cut.main),
            ("before", wrong.lsn() - 1, before),
            ("wrong", wrong.lsn(), after),
            ("tip", tip.through(), after),
        ] {
            fs::write(path.with_extension("head"), head.to_bytes()).unwrap();
            let name = "suite::bank_world::archive::bank_archive_selects_exact_authority_history_and_effect_boundary";
            let status = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name])
                .env(CHILD, &path)
                .env("WORTH_POINT", lsn.to_string())
                .env("WORTH_STAGE", stage)
                .status()
                .unwrap();
            assert!(status.success(), "{stage}");
        }
        assert_eq!(driver.0.load(Ordering::SeqCst), 1);
    });
}
