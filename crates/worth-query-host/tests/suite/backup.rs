use super::fixture::{config, part, principal, Cad, Edit, EDITOR};
use worth_query_host::{
    Acted, BackupArchive, BackupId, BackupRequest, Error, Home, RamDisk, RamMedia, RecoveryLimits,
    Run,
};

#[test]
fn offline_inspection_binds_release_and_reports_the_durable_cut() {
    let parent = std::env::temp_dir();
    #[cfg(unix)]
    let parent = parent.canonicalize().unwrap();
    let dir = parent.join(format!("worth-backup-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let source = RamDisk::new();
    let builder = Home::<Cad>::builder(RamMedia::new(&source), config());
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
            .act::<Edit, _>(Run::Fresh, editor, None, |write| {
                write.insert(part("bolt", 1, 1))
            })
            .and_then(Acted::executed)
            .unwrap();
        let main = session.pin().unwrap().commit();
        let mut archive = BackupArchive::create(&dir).unwrap();
        assert!(BackupArchive::open(&dir).is_err());
        let gesture = session.begin_gesture().unwrap();
        assert!(matches!(
            home.storage().backup(&mut archive, request),
            Err(Error::SpeculativeBranches)
        ));
        drop(gesture);
        let receipt = home.storage().backup(&mut archive, request).unwrap();
        assert_eq!(receipt.cut.main, main);
        receipt
    };
    source.crash();
    let id = BackupId::from_bytes(receipt.id.to_bytes());
    let verified = BackupArchive::open(&dir)
        .unwrap()
        .verify(id, limits)
        .unwrap();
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
}

#[test]
fn compile_fences_keep_storage_and_verification_operator_only() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/backup_*.rs");
}

#[test]
fn offline_inspection_follows_frozen_grants_and_held_preview_effects() {
    use super::effects_and_schedules::{builder, enroll, intent, ticket, Notify};
    let clock = super::fixture::clock();
    let builder = builder(&clock);
    let release = builder.installed_release([1; 32]).unwrap();
    let (home, _) = builder.open().unwrap();
    let session = home.session(enroll(&home, "editor")).unwrap();
    let row = ticket(&session);
    let branch = home.fork_environment(&session, "preview").unwrap();
    session.branches().switch(branch).unwrap();
    let id = session
        .act::<Notify, _>(Run::Fresh, row.id(), None, |w| w.send_effect(intent(9)))
        .and_then(Acted::executed)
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
    let receipt = home.storage().backup(&mut archive, request).unwrap();
    drop(archive);
    let verified = BackupArchive::open(&dir)
        .unwrap()
        .verify(receipt.id, limits)
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(verified.inspect(&release, limits).unwrap().branches, 2);
    let held = home.effects().effect(id).unwrap();
    assert_eq!(held.origin(), branch);
    assert!(!held.is_dispatchable());
}
