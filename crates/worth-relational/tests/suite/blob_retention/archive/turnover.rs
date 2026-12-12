use super::*;
use worth_store::{FaultEffect, FaultPlan, MediaOp};
fn write(home: &Home) {
    home.act(MAIN, |tx| {
        tx.put_record(principal(3), vec![Value::UInt(42)])
    })
    .unwrap();
}

#[test]
fn full_destination_keeps_hold_across_checkpoint_reclaim_and_close() {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    let media = GatedMedia::new(&RamDisk::new(), Gated::ArchiveSync, &Arc::default());
    let mut dst = BackupArchive::on_media(media.clone(), DirectoryMode::CreateOnly).unwrap();
    let base = home
        .start_archive(&mut dst, plan(1 << 20), [3; 32])
        .unwrap();
    let ack = home.store().activate_archive(&base).unwrap().acknowledged;
    write(&home);
    for operation in 0..3 {
        media.fail_next(
            MediaOp::Sync,
            worth_store::Error::Media {
                op: MediaOp::Sync,
                name: "archive".into(),
                kind: std::io::ErrorKind::StorageFull,
                detail: "full".into(),
            },
        );
        let result = match operation {
            0 => home.archive_checkpoint(&mut dst).map(drop),
            1 => home
                .reclaim_with_archive(ReclaimLimits::UNBOUNDED, Some(&mut dst))
                .map(drop),
            _ => home.close_with_archive(Some(&mut dst), no_record),
        };
        assert!(matches!(
            result,
            Err(Error::Store(worth_store::Error::Media {
                kind: std::io::ErrorKind::StorageFull,
                ..
            }))
        ));
        let status = home.store().archive_status().unwrap().unwrap();
        assert_eq!(status.acknowledged, ack);
        assert!(status.bytes_at_risk > 0);
    }
    home.close_with_archive(Some(&mut dst), no_record).unwrap();
    let status = home.store().archive_status().unwrap().unwrap();
    assert_eq!(status.bytes_at_risk, 0);
    assert_eq!(status.retired_through, base.cut.through + 1);
}

#[test]
fn rotation_survives_two_crashes_at_each_media_step() {
    for source in [false, true] {
        for edge in [FaultEffect::CrashBefore, FaultEffect::CrashAfter] {
            for nth in 1.. {
                assert!(nth < 4096, "rotation failed to terminate");
                let disk = RamDisk::new();
                let sink = RamDisk::new();
                let home = open(&disk, schema(), &clock());
                let mut dst = archive(&sink);
                let base = home
                    .start_archive(&mut dst, plan(1 << 20), [3; 32])
                    .unwrap();
                let old = home
                    .store()
                    .activate_archive(&base)
                    .unwrap()
                    .acknowledged
                    .unwrap();
                write(&home);
                drop((home, dst));
                let faults = FaultPlan::crash_at_step(nth, edge);
                let media = |disk, here| {
                    RamMedia::with_faults(disk, if here { faults } else { FaultPlan::none() })
                };
                let mut dst = BackupArchive::on_media(
                    Arc::new(media(&sink, !source)),
                    DirectoryMode::ExistingOnly,
                );
                let mut req = plan(1 << 20).request;
                req.attempt = [47; 32];
                let result = dst
                    .as_mut()
                    .map_err(|e| Error::Store(e.clone()))
                    .and_then(|dst| {
                        let (home, _) =
                            Home::open(media(&disk, source), schema(), config(&clock()))?;
                        home.rotate_archive(dst, req, [3; 32])
                    });
                drop(dst);
                if disk.crashes() + sink.crashes() == 0 {
                    result.unwrap();
                    assert!(nth >= 3);
                    break;
                }
                assert_eq!(
                    disk.crashes() + sink.crashes(),
                    1,
                    "{source} {nth} {result:?}"
                );
                if source {
                    sink.crash();
                } else {
                    disk.crash();
                }
                // Crash again as recovery publishes its new incarnation.
                let second = RamMedia::with_faults(
                    &disk,
                    FaultPlan::crash_at(MediaOp::AtomicReplace, 1, edge),
                );
                assert!(Home::open(second, schema(), config(&clock())).is_err());
                assert_eq!(disk.crashes(), 2);
                let mut vault = BackupArchive::on_media(
                    Arc::new(RamMedia::new(&sink)),
                    DirectoryMode::ExistingOnly,
                )
                .unwrap();
                vault.verify_chain(old, req.limits).unwrap();
                let home = open(&disk, schema(), &clock());
                assert_eq!(
                    home.begin(MAIN, None)
                        .unwrap()
                        .record(principal(3))
                        .unwrap(),
                    Some(vec![Value::UInt(42)])
                );
                let current = home
                    .store()
                    .archive_status()
                    .unwrap()
                    .unwrap()
                    .acknowledged
                    .unwrap();
                vault.verify_chain(current, req.limits).unwrap();
                let status = home.store().archive_status().unwrap().unwrap();
                assert_eq!(
                    status.state,
                    ArchiveState::Active,
                    "source={source} edge={edge:?} step={nth} result={result:?}"
                );
                let end = home.archive_checkpoint(&mut vault).unwrap();
                let tip = home
                    .store()
                    .archive_status()
                    .unwrap()
                    .unwrap()
                    .acknowledged
                    .unwrap();
                assert_eq!(tip.through(), end);
                vault.verify_chain(tip, req.limits).unwrap();
            }
        }
    }
}

#[test]
fn killed_directory_writer_reopens_the_rotated_chain_and_read_only_copy() {
    use std::{
        fs,
        io::{BufRead, Write},
        process::{Command, Stdio},
    };
    use worth_store::FsMedia;
    const CHILD: &str = "WORTH_ARCHIVE_WRITER_PATH";
    let reopen = |root: &std::path::Path| {
        Home::open(
            FsMedia::open(root.join("source")).unwrap(),
            schema(),
            config(&clock()),
        )
        .unwrap()
        .0
    };
    if let Some(path) = std::env::var_os(CHILD) {
        let root = std::path::PathBuf::from(path);
        let home = reopen(&root);
        let mut dst = BackupArchive::create(root.join("vault")).unwrap();
        let base = home
            .start_archive(&mut dst, plan(1 << 20), [3; 32])
            .unwrap();
        home.store().activate_archive(&base).unwrap();
        write(&home);
        let mut request = plan(1 << 20).request;
        request.attempt = [19; 32];
        let (old, _) = home.rotate_archive(&mut dst, request, [3; 32]).unwrap();
        home.act(MAIN, |tx| {
            tx.put_record(principal(3), vec![Value::UInt(43)])
        })
        .unwrap();
        let tip = home
            .archive_step(&mut dst, 16)
            .unwrap()
            .acknowledged
            .unwrap();
        fs::write(root.join("old"), old.to_bytes()).unwrap();
        fs::write(root.join("tip"), tip.to_bytes()).unwrap();
        writeln!(std::io::stdout(), "rotated").unwrap();
        std::io::stdout().flush().unwrap();
        std::thread::park();
        return;
    }
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .canonicalize()
        .unwrap()
        .join(format!("rotated-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("killed_directory_writer_reopens")
        .arg("--nocapture")
        .env(CHILD, &root)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let lines = std::io::BufReader::new(child.stdout.take().unwrap());
    assert!(lines.lines().any(|line| line.unwrap().ends_with("rotated")));
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    let receipt =
        |name| worth_store::RangeReceipt::from_bytes(&fs::read(root.join(name)).unwrap()).unwrap();
    let tip = receipt("tip");
    let old = receipt("old");
    assert!(tip.through() > old.through());
    for _ in 0..2 {
        let home = reopen(&root);
        assert_eq!(
            home.store().archive_status().unwrap().unwrap().acknowledged,
            Some(tip)
        );
    }
    let copy = root.join("copy");
    fs::create_dir(&copy).unwrap();
    let mut original = Vec::new();
    for file in fs::read_dir(root.join("vault")).unwrap() {
        let file = file.unwrap();
        let path = copy.join(file.file_name());
        fs::copy(file.path(), &path).unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        original.push((path.clone(), permissions.clone()));
        permissions.set_readonly(true);
        fs::set_permissions(path, permissions).unwrap();
    }
    let dst = BackupArchive::open(&copy).unwrap();
    for end in [old, tip] {
        let limits = RecoveryLimits::default();
        let chain = dst.verify_chain(end, limits).unwrap();
        let point = chain.point(end.through()).unwrap();
        inspect_prefix(
            &chain,
            point,
            point.home(),
            ([2; 32], [3; 32]),
            &schema(),
            limits,
        )
        .unwrap();
    }
    drop(dst);
    for (path, permissions) in original {
        fs::set_permissions(path, permissions).unwrap();
    }
    fs::remove_dir_all(root).unwrap();
}
