use worth_query_open::OpenErrorExt;
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::{OpsCommittedExt, OpsSessionBranchesExt, OpsSessionExt};
mod transient;
// A disconnected restore only gets the verified archive and operator inputs.
use super::super::{
    directory_open::in_directory,
    fixture::{clock, text, HOME},
};
use super::{
    archive::plan,
    pocket_totals::{add, pair},
    program::*,
};
use std::{
    io::Read,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};
use worth_query_decl::lowering::Disclosed;
use worth_query_decl::EntityRef;
use worth_query_host::{Frame, HomeId, Session, SnapshotRead, MAIN};
use worth_query_open::{CursorKey, DirectoryMode, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::BackupArchive;
use worth_query_ops::TagChange;
use worth_store::{FaultEffect, FaultPlan, MediaOp};

const CHILD: HomeId = HomeId::from_bytes([71; 16]);
fn config() -> HomeConfig {
    HomeConfig::new(CHILD, clock(), CursorKey::new([27; 32]))
}

fn attach(who: &Session<Bank>, id: EntityRef<Account>, bytes: &[u8]) -> u64 {
    let mut writer = who.upload_blob().unwrap();
    writer.push(bytes).unwrap();
    let ticket = writer.commit().unwrap();
    let encoded = worth_query_decl::InlineBytes::<64>::new(
        worth_query_decl::lowering::encode_column(&ticket)
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    who.act(worth_query_host::Run::fresh(Teller::ops([
        BankOp::AttachAccountCollateral {
            account: id,
            ticket: encoded,
        },
    ])))
    .and_then(worth_query_host::Acted::executed)
    .unwrap()
    .1
    .lsn()
}

#[test]
fn checkpoint_drill_restores_governed_history_and_stays_inert_after_cold_open() {
    in_directory("checkpoint-drill", |path| {
        let request = plan().request;
        let mut archive = BackupArchive::create(path).unwrap();
        let source = home();
        let teller = member(&source, "teller", TELLER);
        let clerk = member(&source, "clerk", CLERK);
        let account = open_account(&teller, NORTH, open_hub(&teller), "ada").account;
        let bytes = b"shared collateral".repeat(6000);
        attach(&teller, account, &bytes);
        add(&teller, account, 75);
        let previous = teller.pin().unwrap().commit();
        teller
            .branches()
            .change_tag(MAIN, 7, TagChange::Create(previous))
            .unwrap();
        let (fork, _) = diverge(
            &teller,
            [BankOp::AddAccountBalance { account, delta: 30 }],
            [BankOp::AddAccountBalance {
                account,
                delta: -20,
            }],
        );
        let fork_head = teller
            .pin_at(worth_query_host::PinTarget::Branch(fork))
            .unwrap()
            .commit();
        let our_head = teller.pin().unwrap().commit();
        merge(&teller, fork, None);
        let merged = teller.pin().unwrap().commit();
        let regulator = act_teller(&teller, [BankOp::InsertRegulator { code: 67 }])
            .unwrap()
            .regulators[0];
        assert_eq!(teller.pin().unwrap().commit(), merged);
        act_teller(
            &teller,
            [
                BankOp::SealAccountPin {
                    account,
                    pin: text("1234"),
                    master_key_byte: 9,
                },
                BankOp::ClearAccountCollateral { account },
                BankOp::ScheduleDailyTeller,
            ],
        )
        .unwrap();
        act(
            &teller,
            Reserve {
                owner: account,
                summary: None,
                allocations: worth_query_decl::BoundedVec::new(vec![]).unwrap(),
                notice_operation: Some(19),
                check_initial_sum: None,
            },
        )
        .unwrap();
        assert_eq!(
            worth_query_ops::OpsHome::new(&source)
                .due_effects(5)
                .unwrap()
                .len(),
            1
        );
        assert!(worth_query_ops::OpsHome::new(&source)
            .next_wake(MAIN)
            .unwrap()
            .is_some());
        let head = teller.pin().unwrap().commit();
        let who = teller.principal();
        let reader = clerk.principal();
        let mut parked = teller.upload_blob().unwrap();
        parked.push(b"unfinished upload").unwrap();
        parked.flush().unwrap();
        drop(parked);
        let mut detached = teller.upload_blob().unwrap();
        detached.push(b"unattached upload").unwrap();
        let _ticket = detached.commit().unwrap();
        let receipt = worth_query_ops::OpsHome::new(&source)
            .backup(&mut archive, request)
            .unwrap();
        drop((teller, clerk, source, archive));
        let archive = BackupArchive::open(path).unwrap();
        let verified = archive.verify(receipt.id, request.limits).unwrap();
        let hooks = BankHooks::default();
        let calls = hooks.schedule_calls.clone();
        let child = path.with_extension("child");
        let builder = |mode| {
            let later = clock();
            later.advance(Duration::from_secs(30)).unwrap();
            super::program::pricing(worth_query_open::HomeBuilder::<Bank>::directory(
                &child,
                mode,
                HomeConfig::new(CHILD, later, CursorKey::new([9; 32])),
            ))
            .provide(hooks.clone())
        };
        let (first, report) = builder(DirectoryMode::CreateOnly)
            .recovery_source(worth_query_open::RecoveryOptions::new(
                HOME,
                request.deployment,
            ))
            .restore_isolated(verified)
            .unwrap();
        assert_eq!(report.point().base(), receipt.id);
        assert_eq!(report.point().archive_id(), None);
        assert_eq!(report.prefix.excluded_uploads, 1);
        assert_eq!(report.prefix.excluded_finished, 1);
        assert_eq!(report.prefix.attached_tickets, 1);
        assert_eq!(report.point().home(), HOME);
        assert_eq!(report.point().lsn(), receipt.cut.through);
        assert_eq!(report.destination, CHILD);
        assert!(report.destination_epoch > receipt.cut.epoch);
        assert_eq!(
            (
                report.prefix.applied,
                report.prefix.main_head,
                report.prefix.effects.pending
            ),
            (0, head, 1)
        );
        assert_eq!((report.prefix.blobs, report.prefix.tags), (1, 1));
        drop(archive);
        std::fs::remove_dir_all(path).unwrap();
        let check = |child: worth_query_open::IsolatedHome<Bank>| {
            let pin = child.inspect(reader).unwrap();
            assert_eq!(pin.commit(), head);
            assert_eq!(pin.tag(7).unwrap(), Some(previous));
            let row = pin.view(account).unwrap();
            assert_eq!((row.balance.total(), row.available_credit), (110, 390));
            assert_eq!(row.tax_id, Disclosed::Withheld);
            assert_eq!(pair(&pin, account, 7), (1, 75));
            assert_eq!(child.inspect_branch(who, fork).unwrap().commit(), fork_head);
            let info = child
                .inspect_at(who, MAIN, merged)
                .unwrap()
                .commit_info()
                .unwrap()
                .unwrap();
            assert_eq!(info.parents(), &[our_head, fork_head]);
            assert_eq!(
                child
                    .inspect_home_row(who, regulator)
                    .unwrap()
                    .decode()
                    .unwrap()
                    .code,
                67
            );
            let past = child.inspect_at(who, MAIN, previous).unwrap();
            let mut got = Vec::new();
            past.open_blob(account, Account::COLLATERAL)
                .unwrap()
                .unwrap()
                .read_to_end(&mut got)
                .unwrap();
            assert_eq!(got, bytes);
            assert!(matches!(
                child
                    .inspect_at(reader, MAIN, previous)
                    .unwrap()
                    .open_blob(account, Account::COLLATERAL),
                Err(ref e) if e.code() == "HOST_WITHHELD"));
            assert!(child
                .inspect(who)
                .unwrap()
                .open_blob(account, Account::COLLATERAL)
                .unwrap()
                .is_none());
            drop((past, pin));
            child.close().unwrap();
        };
        check(first);
        assert!(builder(DirectoryMode::ExistingOnly).open().is_err());
        assert!(builder(DirectoryMode::ExistingOnly)
            .recovery_source(worth_query_open::RecoveryOptions::new(HOME, [99; 32]))
            .open_isolated()
            .is_err());
        check(
            builder(DirectoryMode::ExistingOnly)
                .recovery_source(worth_query_open::RecoveryOptions::new(
                    HOME,
                    request.deployment,
                ))
                .open_isolated()
                .unwrap(),
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn isolated_seed_refuses_wrong_inputs_and_interrupted_checkpoints() {
    in_directory("isolated-fault", |path| {
        let mut archive = BackupArchive::create(path).unwrap();
        let source = home();
        let who = member(&source, "reader", TELLER).principal();
        let request = plan().request;
        let receipt = worth_query_ops::OpsHome::new(&source)
            .backup(&mut archive, request)
            .unwrap();
        let verified = || archive.verify(receipt.id, request.limits).unwrap();
        for (parent, deployment) in [
            (HOME, [0; 32]),
            (HomeId::from_bytes([4; 16]), request.deployment),
            (CHILD, request.deployment),
        ] {
            let disk = RamDisk::new();
            let result = super::program::pricing(worth_query_open::HomeBuilder::<Bank>::new(
                RamMedia::new(&disk),
                config(),
            ))
            .provide(BankHooks::default())
            .recovery_source(worth_query_open::RecoveryOptions::new(parent, deployment))
            .restore_isolated(verified());
            let error = result.err().unwrap();
            if parent == CHILD {
                assert!(
                    matches!(error, ref __e if __e.code() == "REL_ENVIRONMENT_FORK_SHARES_HOME")
                );
            } else if parent != HOME {
                assert_eq!(error.foreign_home(), Some(HOME));
            } else {
                assert!(
                    matches!(error, ref __e if __e.code() == "REL_SCHEMA" && __e.to_string().contains("incompatible backup release"))
                );
            }
            assert!(disk.contents("manifest").is_none());
        }
        // Empty index, epoch reservation, page index, manifest publication.
        for (nth, effect) in [
            (3, FaultEffect::CrashAfter),
            (4, FaultEffect::CrashBefore),
            (4, FaultEffect::CrashAfter),
        ] {
            let disk = RamDisk::new();
            let media = RamMedia::with_faults(
                &disk,
                FaultPlan::crash_at(MediaOp::AtomicReplace, nth, effect),
            );
            let result = super::program::pricing(worth_query_open::HomeBuilder::<Bank>::new(
                media,
                config(),
            ))
            .provide(BankHooks::default())
            .recovery_source(worth_query_open::RecoveryOptions::new(
                HOME,
                request.deployment,
            ))
            .restore_isolated(verified());
            assert!(result.is_err());
            assert_eq!(disk.crashes(), 1);
            let open = || {
                super::program::pricing(worth_query_open::HomeBuilder::<Bank>::new(
                    RamMedia::new(&disk),
                    config(),
                ))
                .provide(BankHooks::default())
            };
            assert!(open().open().is_err());
            let reopened = open()
                .recovery_source(worth_query_open::RecoveryOptions::new(
                    HOME,
                    request.deployment,
                ))
                .open_isolated();
            if nth == 4 && effect == FaultEffect::CrashAfter {
                let child = reopened.unwrap();
                assert_eq!(child.inspect(who).unwrap().commit(), receipt.cut.main);
                child.close().unwrap();
            } else {
                assert!(reopened.is_err());
            }
        }
    });
}

#[test]
fn isolated_backup_and_restore_are_quiet_for_hidden_edit_twins() {
    for hidden in [false, true] {
        in_directory("isolated-quiet", |path| {
            let source = home();
            let teller = member(&source, "teller", TELLER);
            let clerk = member(&source, "clerk", CLERK);
            let account = open_account(&teller, NORTH, open_hub(&teller), "ada").account;
            let mut stream = clerk.changes().unwrap();
            let count = Arc::new(AtomicUsize::new(0));
            let wakes = count.clone();
            stream
                .on_dirty(move || {
                    wakes.fetch_add(1, Ordering::SeqCst);
                })
                .unwrap();
            if hidden {
                act_teller(
                    &teller,
                    [BankOp::SetAccountSsn {
                        account,
                        ssn: Some(text("123")),
                    }],
                )
                .unwrap();
            }
            let feed = worth_query_ops::OpsHome::new(&source)
                .diagnostics()
                .subscribe_transactions()
                .unwrap();
            let mut archive = BackupArchive::create(path).unwrap();
            let request = plan().request;
            let receipt = worth_query_ops::OpsHome::new(&source)
                .backup(&mut archive, request)
                .unwrap();
            let (child, _) = super::program::pricing(worth_query_open::HomeBuilder::<Bank>::new(
                RamMedia::new(&RamDisk::new()),
                config(),
            ))
            .provide(BankHooks::default())
            .recovery_source(worth_query_open::RecoveryOptions::new(
                HOME,
                request.deployment,
            ))
            .restore_isolated(archive.verify(receipt.id, request.limits).unwrap())
            .unwrap();
            assert_eq!(
                child
                    .inspect(clerk.principal())
                    .unwrap()
                    .view(account)
                    .unwrap()
                    .ssn,
                Disclosed::Withheld
            );
            child.close().unwrap();
            assert_eq!(count.load(Ordering::SeqCst), 0);
            assert!(matches!(stream.poll().unwrap(), Frame::Quiet));
            assert!(feed.poll().unwrap().unwrap().is_empty());
        });
    }
}

#[test]
fn speculative_archive_point_is_inspectable_but_never_advanced_by_restore() {
    in_directory("speculative-cut", |path| {
        let mut archive = BackupArchive::create(path).unwrap();
        let source = home();
        let teller = member(&source, "teller", TELLER);
        let storage = &source;
        let plan = plan();
        let base = worth_query_ops::OpsHome::new(storage)
            .start_archive(&mut archive, plan)
            .unwrap();
        worth_query_ops::OpsHome::new(storage)
            .activate_archive(&base)
            .unwrap();
        let gesture = teller.begin_gesture().unwrap();
        gesture.cancel().unwrap();
        let tip = worth_query_ops::OpsHome::new(storage)
            .archive_step(&mut archive, 4)
            .unwrap()
            .acknowledged
            .unwrap();
        let chain = archive.coverage(tip, plan.request.limits).unwrap();
        let point = chain.at_lsn(base.cut.through + 1).unwrap();
        assert!(tip.through() > point.lsn());
        let release = super::program::pricing(worth_query_open::HomeBuilder::<Bank>::new(
            RamMedia::new(&RamDisk::new()),
            HomeConfig::new(HOME, clock(), CursorKey::new([7; 32])),
        ))
        .provide(BankHooks::default())
        .installed_release(plan.request.deployment)
        .unwrap();
        let prefix = chain.select(point).unwrap();
        assert_eq!(
            prefix
                .inspect(&release, plan.request.limits)
                .unwrap()
                .branches,
            2
        );
        let disk = RamDisk::new();
        let builder = || {
            super::program::pricing(worth_query_open::HomeBuilder::<Bank>::new(
                RamMedia::new(&disk),
                config(),
            ))
            .provide(BankHooks::default())
            .recovery_source(worth_query_open::RecoveryOptions::new(
                HOME,
                plan.request.deployment,
            ))
        };
        assert!(
            matches!(builder().restore_through(prefix).map_err(worth_query_runtime::error_into_inner), Err(worth_query_runtime::ErrorInner::SpeculativeCut{point:ref refused, gesture: Some(MAIN)}) if **refused==point)
        );
        assert!(disk.contents("manifest").is_none());
        let end = chain.at_lsn(tip.through()).unwrap();
        let (child, report) = builder()
            .restore_through(chain.select(end).unwrap())
            .unwrap();
        assert_eq!(report.point(), end);
        child.close().unwrap();
    });
}
