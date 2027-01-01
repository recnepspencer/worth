mod delegated_reads;
mod prefix_receipts;
mod publications;
mod reset;
mod wide_transfers;
use super::fixture::{config, principal, Cad, EDITOR};
use crate::suite::fixture::cad;

use worth_query_open::{RamDisk, RamMedia, RecoveryLimits};
use worth_query_ops::{BackupArchive, BackupId, BackupRequest};

#[test]
fn offline_inspection_binds_release_and_reports_the_durable_cut() {
    let parent = std::env::temp_dir();
    #[cfg(unix)]
    let parent = parent.canonicalize().unwrap();
    let dir = parent.join(format!("worth-backup-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let source = RamDisk::new();
    let builder = cad(worth_query_open::HomeBuilder::<Cad>::new(
        RamMedia::new(&source),
        config(),
    ));
    let release = builder.installed_release([1; 32]).unwrap();
    let wrong = builder.installed_release([2; 32]).unwrap();
    let limits = RecoveryLimits::default();
    let request = BackupRequest {
        attempt: [3; 32],
        deployment: [1; 32],
        limits,
    };
    let receipt = {
        let (home, _) = builder.open().unwrap();
        let editor = principal(&home, "editor", EDITOR);
        let session = home.session(editor).unwrap();
        session
            .act(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("bolt"),
                x: 1,
                y: 1,
            })
            .unwrap();
        worth_query_ops::OpsHome::new(&home)
            .set_schedule_posture(worth_query_ops::SchedulePosture::Paused)
            .unwrap();
        worth_query_ops::OpsHome::new(&home)
            .set_effect_posture(worth_query_ops::EffectPosture::Scoped([7, 12].into()))
            .unwrap();
        let main = session.pin().unwrap().commit();
        let mut archive = BackupArchive::create(&dir).unwrap();
        assert!(BackupArchive::open(&dir).is_err());
        let gesture = session.begin_gesture().unwrap();
        assert!(matches!(
            worth_query_ops::OpsHome::new(&home).backup(&mut archive, request),
            Err(ref e) if e.code() == "REL_SPECULATIVE_BRANCHES"
        ));
        drop(gesture);
        let receipt = worth_query_ops::OpsHome::new(&home)
            .backup(&mut archive, request)
            .unwrap();
        assert_eq!(receipt.cut.main, main);
        receipt
    };
    source.crash();
    let id = BackupId::from_bytes(receipt.id.to_bytes());
    let archive = BackupArchive::open(&dir).unwrap();
    let verified = archive.verify(id, limits).unwrap();
    #[cfg(not(windows))]
    std::fs::remove_dir_all(dir).unwrap();
    assert!(verified.inspect(&wrong, limits).is_err());
    let report = verified.inspect(&release, limits).unwrap();
    assert_eq!(report.cut, receipt.cut);
    assert_eq!(report.branches, 1);
    assert!(report.commits >= 2 && report.entries > 0);
    assert_eq!(
        verified
            .inspect(
                &release,
                RecoveryLimits {
                    max_entries: report.entries,
                    ..limits
                }
            )
            .unwrap(),
        report
    );
    for max_entries in [0, report.entries - 1] {
        assert!(verified
            .inspect(
                &release,
                RecoveryLimits {
                    max_entries,
                    ..limits
                }
            )
            .is_err());
    }
    // Windows keeps the archive lease open for the verified base's lifetime.
    #[cfg(windows)]
    {
        drop(archive);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn offline_inspection_follows_frozen_grants_and_held_preview_effects() {
    use super::effects_and_schedules::{builder, enroll, ticket, OpsNotifyOp, SendEffect};
    let clock = super::fixture::clock();
    let builder = builder(&clock);
    let release = builder.installed_release([1; 32]).unwrap();
    let (home, _) = builder.open().unwrap();
    use worth_query_decl::{Ability, Rights};
    use worth_query_host::{Grant, GrantTarget, MAIN};
    use worth_query_ops::ArchivePlan;
    let actor = enroll(&home, "editor");
    let session = home.session(actor).unwrap();
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"delete"),
            actor,
            Rights::of(&[Ability::Delete]),
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
    let _row = ticket(&session);
    let branch = worth_query_ops::OpsHome::new(&home)
        .fork_environment(&session, "preview")
        .unwrap();
    session.branches().switch(branch).unwrap();
    let id = session
        .observe_publication(|session| {
            session.act(SendEffect::one(OpsNotifyOp::SendOpsEffect { operation: 9 }))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap()
        .1
        .effects()[0];
    let parent = std::env::temp_dir().canonicalize().unwrap();
    let dir = parent.join(format!("worth-preview-backup-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let limits = RecoveryLimits::default();
    let request = BackupRequest {
        attempt: [4; 32],
        deployment: [1; 32],
        limits,
    };
    let mut archive = BackupArchive::create(&dir).unwrap();
    let storage = &home;
    let receipt = worth_query_ops::OpsHome::new(storage)
        .backup(&mut archive, request)
        .unwrap();
    let plan = ArchivePlan {
        archive_id: [8; 32],
        request: BackupRequest {
            attempt: [5; 32],
            ..request
        },
        hold_bytes_cap: 1 << 24,
        max_frames_per_range: 16,
    };
    let base = worth_query_ops::OpsHome::new(storage)
        .start_archive(&mut archive, plan)
        .unwrap();
    worth_query_ops::OpsHome::new(storage)
        .activate_archive(&base)
        .unwrap();
    session.branches().switch(MAIN).unwrap();
    let next = worth_query_ops::OpsHome::new(&home)
        .fork_environment(&session, "candidate")
        .unwrap();
    session.branches().switch(next).unwrap();
    let (_, added) = session
        .observe_publication(|session| {
            session.act(SendEffect::one(OpsNotifyOp::SendOpsEffect {
                operation: 10,
            }))
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    assert!(worth_query_ops::OpsHome::new(&home)
        .due_effects(8)
        .unwrap()
        .is_empty());
    session.branches().switch(MAIN).unwrap();
    session.branches().delete("candidate").unwrap();
    let tip = worth_query_ops::OpsHome::new(storage)
        .archive_step(&mut archive, 16)
        .unwrap()
        .acknowledged
        .unwrap();
    drop(archive);
    {
        let archive = BackupArchive::open(&dir).unwrap();
        let coverage = archive.coverage(tip, limits).unwrap();
        let inspect = |lsn| {
            let point = coverage.at_lsn(lsn).unwrap();
            let report = coverage
                .select(point)
                .unwrap()
                .inspect(&release, limits)
                .unwrap();
            assert_eq!(report.main_head, base.cut.main);
            assert_eq!(report.applied, lsn - base.cut.through);
            report
        };
        let before = inspect(base.cut.through);
        let during = inspect(added.lsn());
        let after = inspect(tip.through());
        assert_eq!((before.branches, before.effects.pending), (2, 1));
        assert_eq!((during.branches, during.effects.pending), (3, 2));
        assert_eq!((after.branches, after.effects.pending), (2, 1));
        assert_eq!(during.effects.cancelled, 0);
        assert_eq!(after.effects.cancelled, 1);
        assert!(during.home_grants > before.home_grants);
        assert_eq!(after.home_grants, before.home_grants);
    }
    let archive = BackupArchive::open(&dir).unwrap();
    let verified = archive.verify(receipt.id, limits).unwrap();
    #[cfg(not(windows))]
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(verified.inspect(&release, limits).unwrap().branches, 2);
    // Windows keeps the archive lease open for the verified base's lifetime.
    #[cfg(windows)]
    {
        drop(archive);
        std::fs::remove_dir_all(dir).unwrap();
    }
    let held = worth_query_ops::OpsHome::new(&home).effect(id).unwrap();
    assert_eq!(held.origin(), branch);
    assert!(!held.is_dispatchable());
}
