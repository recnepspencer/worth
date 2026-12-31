use super::super::{
    directory_open::in_directory,
    fixture::{clock, grant, HOME},
};
use super::program::{
    act_teller, diverge, member, merge, open_account, open_hub, AllocSpec, Bank, BankHooks, BankOp,
    Reserve, Teller, CLERK, NORTH, TELLER,
};
use worth_query_decl::{Ability, Rights};
use worth_query_host::{Acted, GrantTarget, Home, Run, SnapshotRead, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia, RecoveryLimits};
use worth_query_ops::BreakGlassReason;
use worth_query_ops::{
    ArchivePlan, AuditInterval, AuditSigner, BackupArchive, BackupRequest, BreakGlassRequest,
    SignedAnchor,
};

#[test]
fn audit_bank_window_preserves_every_durable_move() {
    in_directory("audit-bank", |path| {
        let disk = RamDisk::new();
        let open = || {
            super::program::pricing(worth_query_open::HomeBuilder::<Bank>::new(
                RamMedia::new(&disk),
                HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
                    .birth_key(crate::suite::fixture::paired_key()),
            ))
            .provide(BankHooks::default())
            .open()
            .unwrap()
            .0
        };
        let home = open();
        let teller = member(&home, "teller", TELLER);
        let clerk = member(&home, "clerk", CLERK);
        let owner = open_account(&teller, NORTH, open_hub(&teller), "ada").account;
        let mut dst = BackupArchive::create(path).unwrap();
        let limits = RecoveryLimits::default();
        let plan = ArchivePlan {
            archive_id: [12; 32],
            request: BackupRequest {
                attempt: [2; 32],
                deployment: [3; 32],
                limits,
            },
            hold_bytes_cap: 1 << 25,
            max_frames_per_range: 4,
        };
        let storage = &home;
        let base = worth_query_ops::OpsHome::new(storage)
            .start_archive(&mut dst, plan)
            .unwrap();
        worth_query_ops::OpsHome::new(storage)
            .activate_archive(&base)
            .unwrap();
        let side = teller.branches().create("fast").unwrap();
        teller.branches().switch(side).unwrap();
        act_teller(
            &teller,
            [BankOp::AddAccountBalance {
                account: owner,
                delta: 1,
            }],
        )
        .unwrap();
        teller.branches().switch(MAIN).unwrap();
        merge(&teller, side, None);
        let gesture = teller.begin_gesture().unwrap();
        gesture
            .act(Run::fresh(Teller::ops([BankOp::AddAccountBalance {
                account: owner,
                delta: 2,
            }])))
            .and_then(Acted::executed)
            .unwrap();
        gesture.adopt(None).unwrap();
        grant(
            &home,
            ("review", clerk.principal()),
            &[Ability::Approve],
            GrantTarget::Branch(MAIN),
        );
        let (fork, review) = diverge(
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
        let approval = clerk
            .branches()
            .approve(review.proposal().unwrap())
            .unwrap();
        teller
            .branches()
            .merge_branch(fork, Some(review.digest().unwrap()), Some(&approval))
            .unwrap();

        teller.branches().switch(fork).unwrap();
        act_teller(
            &teller,
            [BankOp::AddAccountBalance {
                account: owner,
                delta: 5,
            }],
        )
        .unwrap();
        let pick = teller.pin().unwrap().commit();
        teller.branches().switch(MAIN).unwrap();
        teller.branches().cherry_pick(pick).unwrap();
        grant(
            &home,
            ("glass", clerk.principal()),
            &[Ability::BreakGlass],
            GrantTarget::Branch(MAIN),
        );
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .activate_break_glass(&BreakGlassRequest {
                principal: clerk.principal(),
                branch: MAIN,
                target: GrantTarget::Scope(NORTH),
                rights: Rights::of(&[Ability::ReadSensitive]),
                purpose: None,
                ttl: std::time::Duration::from_secs(60),
                reason: BreakGlassReason::new("sealed incident").unwrap(),
            })
            .unwrap();
        teller
            .act(Run::fresh(Reserve {
                owner,
                summary: Some(worth_query_decl::BoundedString::new("transfer").unwrap()),
                allocations: worth_query_decl::BoundedVec::new(vec![AllocSpec {
                    account: owner,
                    pocket: 7,
                    usd_cents: 60,
                }])
                .unwrap(),
                notice_operation: Some(60),
                check_initial_sum: None,
            }))
            .and_then(Acted::executed)
            .unwrap();
        let drain = |home: &Home<Bank>, dst: &mut BackupArchive| {
            let mut tip = worth_query_ops::OpsHome::new(home)
                .archive_status()
                .unwrap()
                .unwrap()
                .acknowledged
                .unwrap();
            loop {
                let next = worth_query_ops::OpsHome::new(home)
                    .archive_step(dst, 4)
                    .unwrap()
                    .acknowledged
                    .unwrap();
                if next == tip {
                    return tip;
                }
                tip = next;
            }
        };
        drain(&home, &mut dst);
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        drop((teller, clerk));
        home.close().unwrap();
        drop(home);
        let reopened = open();
        let sealed = drain(&reopened, &mut dst);
        // A clean reopen logs nothing. The signed interval ends with the
        // reopened incarnation, which the checkpoint logs before it waits for
        // the archive to take that frame.
        assert!(matches!(
            worth_query_ops::OpsHome::new(&reopened).checkpoint(),
            Err(ref __e) if __e.code() == "STORE_ARCHIVE_BEHIND"));
        let tip = drain(&reopened, &mut dst);
        assert_eq!(tip.through(), sealed.through() + 1);
        let coverage = dst.coverage(tip, limits).unwrap();
        let signer = AuditSigner {
            key_id: [9; 32],
            policy_epoch: 1,
        };
        let start = coverage
            .anchor_request(None, base.cut.through, signer, None)
            .unwrap();
        let end = coverage
            .anchor_request(Some(&start), tip.through(), signer, None)
            .unwrap();
        let mut package = Vec::new();
        // The examiner still verifies the earlier archive against its
        // original pins and checks this one against independent pins.
        let expected = include_bytes!("scoped_births.bin");
        let anchors = [start, end]
            .into_iter()
            .zip([342, 772])
            .map(|(request, offset)| {
                assert_eq!(&expected[offset..offset + 356], request.message());
                SignedAnchor {
                    request,
                    signatures: vec![expected[offset + 357..offset + 421].try_into().unwrap()],
                }
            })
            .collect();
        coverage
            .export_audit(
                AuditInterval {
                    anchors,
                    rollovers: vec![],
                },
                &mut package,
            )
            .unwrap();
        assert!(!package.windows(32).any(|window| window == [19; 32]));
        assert!(
            package == expected,
            "the independent examiner's signed Bank fixture changed"
        );
    });
}

#[test]
fn audit_hidden_elevation_keeps_clerk_frames_cursors_wakes_and_refusals_identical() {
    use super::super::fixture::Held;
    use super::program::{home, Dashboard};
    use std::sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    };
    use worth_query_host::Pace;
    let observe = |elevated| {
        let home = home();
        let teller = member(&home, "teller", TELLER);
        let clerk = member(&home, "clerk", CLERK);
        let responder = member(&home, "responder", CLERK);
        grant(
            &home,
            ("glass", responder.principal()),
            &[Ability::BreakGlass],
            GrantTarget::Branch(MAIN),
        );
        let hub = open_hub(&teller);
        for i in 0..21 {
            open_account(&teller, NORTH, hub, &format!("customer-{i}"));
        }
        let mut live = Held::new(clerk.live(Dashboard, Pace::immediate()).unwrap());
        let wakes = Arc::new(AtomicU64::new(0));
        let count = wakes.clone();
        live.on_dirty(move || {
            count.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
        let initial = live.poll();
        if elevated {
            worth_query_ops::OpsHome::new(&home)
                .governance()
                .activate_break_glass(&BreakGlassRequest {
                    principal: responder.principal(),
                    branch: MAIN,
                    target: GrantTarget::Scope(NORTH),
                    rights: Rights::of(&[Ability::ReadSensitive]),
                    purpose: None,
                    ttl: std::time::Duration::from_secs(60),
                    reason: BreakGlassReason::new("hidden elevation").unwrap(),
                })
                .unwrap();
        }
        let next = live.poll();
        let page = clerk.pin().unwrap().query(Dashboard).unwrap();
        let cursor = page.next().unwrap().as_bytes().to_vec();
        let denied = clerk.branches().delete("absent").unwrap_err().to_string();
        (initial, next, cursor, wakes.load(Ordering::SeqCst), denied)
    };
    assert_eq!(observe(false), observe(true));
}
