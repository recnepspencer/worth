use crate::suite::fixture::{config, open_on, principal, OWNER};
use std::fs;
use worth_query_host::MAIN;
use worth_query_open::{RamDisk, RamMedia, RecoveryLimits};
use worth_query_ops::OpsSessionExt;
use worth_query_ops::{ArchivePlan, AuditEvent, BackupArchive, BackupRequest};

#[test]
fn coverage_preserves_divergent_and_deleted_branch_publications() {
    let dir = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("worth-publications-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let mut archive = BackupArchive::create(&dir).unwrap();
    let home = open_on(RamMedia::new(&RamDisk::new()), config());
    let actor = principal(&home, "owner", OWNER);
    let session = home.session(actor).unwrap();
    let storage = &home;
    let limits = RecoveryLimits::default();
    let base = worth_query_ops::OpsHome::new(storage)
        .start_archive(
            &mut archive,
            ArchivePlan {
                archive_id: [1; 32],
                request: BackupRequest {
                    attempt: [2; 32],
                    deployment: [3; 32],
                    limits,
                },
                hold_bytes_cap: 1 << 24,
                max_frames_per_range: 16,
            },
        )
        .unwrap();
    worth_query_ops::OpsHome::new(storage)
        .activate_archive(&base)
        .unwrap();

    let insert = |name: &str, parent| {
        let (_, receipt) = session
            .observe_publication(|session| {
                session.act(crate::suite::fixture::InsertPart {
                    scope: None,
                    name: crate::suite::fixture::text(name),
                    x: 1,
                    y: 1,
                })
            })
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .unwrap();
        let page = session.commit_log(None, 1).unwrap();
        let head = &page.records()[0];
        assert_eq!(receipt.commit(), Some(head.commit()));
        assert_eq!(head.parents(), &[parent]);
        receipt
    };
    let root = insert("root", base.cut.main);
    let fork_head = root.commit().unwrap();
    let branches = session.branches();
    let feature = branches.create("feature").unwrap();
    branches.switch(feature).unwrap();
    let source = insert("source", fork_head);
    worth_query_ops::OpsHome::new(storage)
        .archive_step(&mut archive, 16)
        .unwrap()
        .acknowledged
        .unwrap();
    branches.switch(MAIN).unwrap();
    let target = insert("target", fork_head);
    let merge = branches.merge_branch(feature, None, None).unwrap();
    let log = session.commit_log(None, 1).unwrap();
    assert_eq!(merge.commit(), Some(log.records()[0].commit()));
    assert_eq!(
        log.records()[0].parents(),
        &[target.commit().unwrap(), source.commit().unwrap()]
    );
    let scratch = branches.create("scratch").unwrap();
    branches.switch(scratch).unwrap();
    let transient = insert("transient", merge.commit().unwrap());
    branches.switch(MAIN).unwrap();
    branches.delete("scratch").unwrap();
    let tip = worth_query_ops::OpsHome::new(storage)
        .archive_step(&mut archive, 16)
        .unwrap()
        .acknowledged
        .unwrap();
    drop(archive);

    let archive = BackupArchive::open(&dir).unwrap();
    let records = archive
        .coverage(tip, limits)
        .unwrap()
        .publications()
        .unwrap();
    assert_eq!(
        u64::try_from(records.len()).unwrap(),
        tip.through() - base.cut.through
    );
    use AuditEvent::{Commit, Delete, Fork, Merge};
    let expected = [
        (MAIN, Commit, root.stamp()),
        (feature, Fork, root.stamp().next_commit().unwrap()),
        (feature, Commit, source.stamp()),
        (MAIN, Commit, target.stamp()),
        (MAIN, Merge, merge.stamp()),
        (scratch, Fork, merge.stamp().next_commit().unwrap()),
        (scratch, Commit, transient.stamp()),
        (scratch, Delete, transient.stamp().next_commit().unwrap()),
    ];
    assert_eq!(records.len(), expected.len());
    for (record, (branch, event, stamp)) in records.iter().zip(expected) {
        assert_eq!(record.stamp, stamp);
        assert_eq!((record.target, record.event), (Some(branch), event));
        assert_eq!(record.refs, [(branch, event)]);
        assert_eq!(
            record.source_head,
            if event == Merge {
                source.commit()
            } else {
                None
            }
        );
    }
    drop(archive);

    let frames = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.to_string_lossy().ends_with("-frames"))
        .unwrap();
    let mut bytes = fs::read(&frames).unwrap();
    bytes[0] ^= 1;
    fs::write(frames, bytes).unwrap();
    let tampered = BackupArchive::open(&dir).unwrap();
    assert!(matches!(
        tampered.coverage(tip, limits),
        Err(ref __e) if __e.code() == "STORE_ARCHIVE_DIVERGED"));
    drop(tampered);
    fs::remove_dir_all(dir).unwrap();
}
