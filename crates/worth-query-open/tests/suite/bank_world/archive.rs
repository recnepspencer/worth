use worth_query_ops::ArchiveState;
mod withdrawn_access;

use super::super::{
    directory_open::in_directory,
    fixture::{grant, HOME},
};
use super::pocket_totals::add;
use super::program::{
    diverge, member, merge, open_account, open_hub, Account, AllocSpec, Bank, BankHooks, BankOp,
    Reserve, CLERK, NORTH, TELLER,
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
use worth_query_decl::{Ability, Timestamp};
use worth_query_host::{CommitId, GrantTarget, IdempotencyKey, MAIN};
use worth_query_open::{Clock, CursorKey, DirectoryMode, HomeConfig, RecoveryLimits};
use worth_query_ops::{
    ArchiveEnd, ArchivePlan, BackupArchive, BackupRequest, Dispatch, DriverOutcome, EffectDriver,
    EffectIntent, Probe, RangeReceipt, ReconcileOutcome,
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
pub(super) fn plan() -> ArchivePlan {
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
    let builder = super::program::pricing(worth_query_open::HomeBuilder::<Bank>::directory(
        path.with_extension("absent"),
        DirectoryMode::ExistingOnly,
        config(Arc::new(Wall(AtomicI64::new(0)))),
    ))
    .provide(BankHooks::default());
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
    assert_eq!(point.archive_id(), Some(tip.archive_id()));
    assert_eq!(
        report.keyed_watermark,
        (stage != "base").then_some(Timestamp::from_unix_micros(110))
    );
    assert_eq!(report.main_head, head);
    // Undo retains a separate history line after the named fork is gone.
    assert_eq!(report.branches, if stage == "base" { 1 } else { 2 });
    assert_eq!(
        report.keyed_receipts,
        u64::from(matches!(stage, "wrong" | "claim" | "tip"))
    );
    assert_eq!(report.effects.pending, u64::from(stage == "wrong"));
    assert_eq!(report.effects.in_flight, u64::from(stage == "claim"));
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
    let id = |name| {
        worth_query_decl::EntityId::from_le_bytes(
            fs::read(path.with_extension(name))
                .unwrap()
                .try_into()
                .unwrap(),
        )
    };
    let owner = worth_query_decl::EntityRef::<Account>::new(id("owner")).unwrap();
    let child = |name: &str| {
        let path = path.with_extension(format!("child-{name}"));
        let config = HomeConfig::new(
            worth_query_host::HomeId::from_bytes([8; 16]),
            Arc::new(Wall(AtomicI64::new(0))),
            CursorKey::new([8; 32]),
        );
        let builder = super::program::pricing(worth_query_open::HomeBuilder::<Bank>::directory(
            &path,
            DirectoryMode::CreateOnly,
            config,
        ))
        .provide(BankHooks::default());
        (
            builder.recovery_source(worth_query_open::RecoveryOptions::new(HOME, [3; 32])),
            path,
        )
    };
    let (builder, _) = child(stage);
    let (child, restored) = if stage == "base" {
        withdrawn_access::stays_withdrawn_unless_acknowledged(
            (|| coverage.select(point).unwrap(), report),
            child,
            (id("clerk"), owner),
        )
    } else {
        assert!(report.later_revocations.is_empty());
        builder.restore_through(verified).unwrap()
    };
    assert_eq!(restored.point(), point);
    assert_eq!(restored.prefix, report);
    let teller = child.inspect(id("teller")).unwrap();
    assert_eq!(teller.commit(), head);
    assert_eq!(
        teller.view(owner).unwrap().balance.total(),
        if stage == "base" { 100 } else { 130 }
    );
    assert_eq!(
        super::pocket_totals::pair(&teller, owner, 7),
        if matches!(stage, "wrong" | "claim" | "tip") {
            (3, 45)
        } else if stage == "before" {
            (2, 105)
        } else {
            (1, 100)
        }
    );
    assert_eq!(
        child.inspect(id("clerk")).unwrap().exists(owner).unwrap(),
        stage == "base"
    );
    drop(teller);
    child.close().unwrap();
    assert_eq!(
        report.applied,
        lsn - coverage
            .at_high_water(Timestamp::from_unix_micros(100))
            .unwrap()
            .first_lsn
    );
}

#[test]
fn before_wrong_batch_archive_selects_exact_authority_history_and_effect_boundary() {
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
        let (home, _) = super::program::pricing(worth_query_open::HomeBuilder::<Bank>::directory(
            source,
            DirectoryMode::CreateOnly,
            config(wall.clone()),
        ))
        .provide(BankHooks::default())
        .open()
        .unwrap();
        let teller = member(&home, "teller", TELLER);
        let clerk = member(&home, "clerk", CLERK);
        let hub = open_hub(&teller);
        let owner = open_account(&teller, NORTH, hub, "ada").account;
        let other = open_account(&teller, NORTH, hub, "bea").account;
        add(&teller, owner, 100);
        let path = source.with_extension("archive");
        fs::create_dir(&path).unwrap();
        let mut dst = BackupArchive::create(&path).unwrap();
        let storage = &home;
        let base = worth_query_ops::OpsHome::new(storage)
            .start_archive(&mut dst, plan())
            .unwrap();
        assert_eq!(
            worth_query_ops::OpsHome::new(storage)
                .archive_status()
                .unwrap()
                .unwrap()
                .state,
            ArchiveState::Starting
        );
        assert!(matches!(
            worth_query_ops::OpsHome::new(storage).archive_step(&mut dst, 1),
            Err(ref __e) if __e.code() == "STORE_ARCHIVE_STATE"));
        assert!(worth_query_ops::OpsHome::new(storage)
            .start_archive(&mut dst, plan())
            .is_err());
        assert!(matches!(
            worth_query_ops::OpsHome::new(&home).checkpoint(),
            Err(ref __e) if __e.code() == "STORE_ARCHIVE_BEHIND"));
        worth_query_ops::OpsHome::new(storage)
            .activate_archive(&base)
            .unwrap();
        wall.0.store(110, Ordering::SeqCst);
        worth_query_ops::OpsHome::new(storage)
            .retire_keyed_runs(std::time::Duration::ZERO)
            .unwrap();
        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(NORTH),
                worth_query_host::grant_named(b"clerk@10"),
            )
        })
        .unwrap();
        wall.0.store(90, Ordering::SeqCst);
        let (fork, _) = diverge(
            &teller,
            [BankOp::AddAccountBalance {
                account: owner,
                delta: 10,
            }],
            [BankOp::AddAccountBalance {
                account: owner,
                delta: 20,
            }],
        );
        merge(&teller, fork, None);
        let merged = teller.pin().unwrap().commit();
        assert_eq!(
            teller
                .history()
                .commit_info(merged)
                .unwrap()
                .unwrap()
                .parents()
                .len(),
            2
        );
        teller.branches().switch(fork).unwrap();
        add(&teller, owner, 5);
        let pick = teller.pin().unwrap().commit();
        teller.branches().switch(MAIN).unwrap();
        teller.branches().cherry_pick(pick).unwrap();
        let before = teller.pin().unwrap().commit();
        assert_eq!(
            super::pocket_totals::pair(&teller.pin().unwrap(), owner, 7),
            (2, 105)
        );
        teller
            .history()
            .undo(&teller.branch_head().unwrap())
            .unwrap();
        assert_eq!(teller.pin().unwrap().commit(), merged);
        teller
            .history()
            .redo(&teller.branch_head().unwrap())
            .unwrap();
        assert_eq!(teller.pin().unwrap().commit(), before);
        grant(
            &home,
            ("delete", teller.principal()),
            &[Ability::Delete],
            GrantTarget::Branch(fork),
        );
        teller.branches().delete("fork").unwrap();
        wall.0.store(130, Ordering::SeqCst);
        let run = Some(IdempotencyKey::unbounded([9; 32]));
        let (_, wrong) = teller
            .observe_publication(|teller| {
                let request = Reserve {
                    owner,
                    summary: None,
                    allocations: worth_query_decl::BoundedVec::new(vec![
                        AllocSpec {
                            account: owner,
                            pocket: 7,
                            usd_cents: -60,
                        },
                        AllocSpec {
                            account: other,
                            pocket: 7,
                            usd_cents: 60,
                        },
                    ])
                    .unwrap(),
                    notice_operation: Some(60),
                    check_initial_sum: None,
                };
                match run {
                    Some(key) => teller.act_keyed(key, request),
                    None => teller.act(request),
                }
            })
            .unwrap();
        let wrong = wrong.unwrap();
        let after = teller.pin().unwrap().commit();
        let driver = Provider(AtomicUsize::new(0));
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .drive_effects(&driver, 1)
                .unwrap()
                .dispatched,
            1
        );
        let mut tip = worth_query_ops::OpsHome::new(storage)
            .archive_step(&mut dst, 4)
            .unwrap()
            .acknowledged
            .unwrap();
        while tip.through() < wrong.lsn() + 2 {
            let next = worth_query_ops::OpsHome::new(storage)
                .archive_step(&mut dst, 4)
                .unwrap()
                .acknowledged
                .unwrap();
            assert!(next.through() > tip.through());
            tip = next;
        }
        let limits = RecoveryLimits::default();
        assert_eq!(tip.through(), wrong.lsn() + 2);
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
                Err(ref __e) if __e.code() == "STORE_OUTSIDE_COVERAGE"));
        }
        assert!(chain.at_lsn(tip.through() + 1).is_err());
        assert_eq!(
            worth_query_ops::OpsHome::new(storage)
                .activate_archive(&base)
                .unwrap()
                .acknowledged,
            Some(tip)
        );
        worth_query_ops::OpsHome::new(storage)
            .end_archive(plan().archive_id, ArchiveEnd::Drain)
            .unwrap();
        fs::write(path.with_extension("tip"), tip.to_bytes()).unwrap();
        for (name, id) in [
            ("teller", teller.principal()),
            ("clerk", clerk.principal()),
            ("owner", owner.id()),
        ] {
            fs::write(path.with_extension(name), id.to_le_bytes()).unwrap();
        }
        drop(chain);
        drop(dst);
        for (stage, lsn, head) in [
            ("base", base.cut.through, base.cut.main),
            ("before", wrong.lsn() - 1, before),
            ("wrong", wrong.lsn(), after),
            ("claim", wrong.lsn() + 1, after),
            ("tip", tip.through(), after),
        ] {
            fs::write(path.with_extension("head"), head.to_bytes()).unwrap();
            let name = "suite::bank_world::archive::before_wrong_batch_archive_selects_exact_authority_history_and_effect_boundary";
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

mod cancellation;
