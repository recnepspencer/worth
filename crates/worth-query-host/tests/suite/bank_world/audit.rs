use super::super::{
    directory_open::in_directory,
    effects_and_schedules::intent,
    fixture::{clock, grant, HOME},
};
use super::pocket_totals::allocation;
use super::program::{
    diverge, member, merge, open_account, open_hub, Account, Bank, Reserve, Teller, CLERK, NORTH,
    TELLER,
};
use worth_query_host::{
    Ability, Acted, ArchivePlan, AuditInterval, AuditSigner, BackupArchive, BackupRequest,
    BreakGlassReason, BreakGlassRequest, CursorKey, GrantTarget, Home, HomeConfig, RamDisk,
    RamMedia, RecoveryLimits, Resolutions, Rights, Run, SignedAnchor, MAIN,
};

#[test]
fn audit_bank_window_preserves_every_durable_move() {
    in_directory("audit-bank", |path| {
        let disk = RamDisk::new();
        let open = || {
            Home::<Bank>::open(
                RamMedia::new(&disk),
                HomeConfig::new(HOME, clock(), CursorKey::new([7; 32])),
            )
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
        let storage = home.storage();
        let base = storage.start_archive(&mut dst, plan).unwrap();
        storage.activate_archive(&base).unwrap();
        let side = teller.branches().create("fast").unwrap();
        teller.branches().switch(side).unwrap();
        super::program::act::<Teller, _>(&teller, |w| w.add(owner, Account::BALANCE, 1)).unwrap();
        teller.branches().switch(MAIN).unwrap();
        merge(&teller, side, &Resolutions::new());
        let gesture = teller.begin_gesture().unwrap();
        gesture
            .act::<Teller, _>(Run::Fresh, gesture.principal(), None, |w| {
                w.add(owner, Account::BALANCE, 2)
            })
            .and_then(Acted::executed)
            .unwrap();
        gesture.adopt().unwrap();
        grant(
            &home,
            ("review", clerk.principal()),
            &[Ability::Approve],
            GrantTarget::Branch(MAIN),
        );
        let (fork, review) = diverge(
            &teller,
            |w| w.add(owner, Account::BALANCE, 10),
            |w| w.add(owner, Account::BALANCE, 20),
        );
        let approval = clerk
            .branches()
            .approve(MAIN, fork, review.digest())
            .unwrap();
        teller
            .branches()
            .merge_branch(
                fork,
                &Resolutions::new(),
                Some(review.digest()),
                Some(&approval),
            )
            .unwrap();

        teller.branches().switch(fork).unwrap();
        super::program::act::<Teller, _>(&teller, |w| w.add(owner, Account::BALANCE, 5)).unwrap();
        let pick = teller.pin().unwrap().commit();
        teller.branches().switch(MAIN).unwrap();
        teller.branches().cherry_pick(pick).unwrap();
        grant(
            &home,
            ("glass", clerk.principal()),
            &[Ability::BreakGlass],
            GrantTarget::Branch(MAIN),
        );
        home.governance()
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
            .act::<Reserve, _>(Run::Fresh, owner.id(), None, |w| {
                w.summary("transfer");
                w.insert(allocation(owner, 7, 60))?;
                w.send_effect(intent(60))
            })
            .and_then(Acted::executed)
            .unwrap();
        let drain = |home: &Home<Bank>, dst: &mut BackupArchive| {
            let mut tip = home
                .storage()
                .archive_status()
                .unwrap()
                .unwrap()
                .acknowledged
                .unwrap();
            loop {
                let next = home
                    .storage()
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
        // Leave a suffix for recovery. The signed interval ends with
        // recovery's durable incarnation and no further business delta.
        let reader_tip = drain(&home, &mut dst);
        drop((teller, clerk, home));
        let reopened = open();
        let tip = drain(&reopened, &mut dst);
        assert_eq!(tip.through(), reader_tip.through() + 1);
        let coverage = dst.coverage(tip, limits).unwrap();
        let signer = AuditSigner {
            key_id: [10; 32],
            policy_epoch: 1,
        };
        let start = coverage
            .anchor_request(None, base.cut.through, signer, None)
            .unwrap();
        let end = coverage
            .anchor_request(Some(&start), tip.through(), signer, None)
            .unwrap();
        let mut package = Vec::new();
        let expected = include_bytes!("audit-collateral.bin");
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
            home.governance()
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

#[test]
fn a_full_archive_refuses_the_first_upload_without_activating_or_blocking_close() {
    in_directory("small-hold", |path| {
        let disk = RamDisk::new();
        let open = || {
            Home::<Bank>::open(
                RamMedia::new(&disk),
                HomeConfig::new(HOME, clock(), CursorKey::new([7; 32])),
            )
            .unwrap()
        };
        let h = open().0;
        let who = member(&h, "teller", TELLER).principal();
        let mut dst = BackupArchive::create(path).unwrap();
        let plan = ArchivePlan {
            archive_id: [4; 32],
            hold_bytes_cap: 4300,
            max_frames_per_range: 16,
            request: BackupRequest {
                attempt: [5; 32],
                deployment: [2; 32],
                limits: RecoveryLimits::default(),
            },
        };
        let base = h.storage().start_archive(&mut dst, plan).unwrap();
        h.storage().activate_archive(&base).unwrap();
        h.close().unwrap();
        drop(h);
        let (h, r) = open();
        assert!(!r.writer_active);
        let teller = h.session(who).unwrap();
        let before = h.media_counters();
        let error = teller.blobs().writer().err().unwrap();
        let m = h.media_counters().since(&before);
        drop(teller);
        assert!(matches!(error, worth_query_host::Error::ArchivePressure));
        assert_eq!((m.writes, m.syncs(), m.atomic_replaces), (0, 0, 0));
        h.close().unwrap();
    });
}
