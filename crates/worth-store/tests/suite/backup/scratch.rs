use super::*;

#[test]
fn scratch_is_private_after_process_exit_and_refuses_unavailable_storage() {
    use std::{env, fs, process};
    const CHILD: &str = "WORTH_SCRATCH_CHILD";
    if let Some(path) = env::var_os(CHILD) {
        let archive = BackupArchive::open(path).unwrap();
        let id = archive.discover(ATTEMPT).unwrap().unwrap();
        match archive.verify_base(id, RecoveryLimits::default()) {
            Ok(_live) => process::exit(37), // bypass all drops
            Err(Error::Media { .. }) => process::exit(38),
            Err(e) => panic!("{e:?}"),
        }
    }
    let dir = crate::scratch_dir("scratch-exit");
    let vault = dir.join("archive");
    let temp = dir.join("private");
    fs::create_dir(&temp).unwrap();
    let small = publish(&mut BackupArchive::create(&vault).unwrap()).unwrap();
    let run = |vault: &std::path::Path, path: &std::path::Path| {
        process::Command::new(env::current_exe().unwrap())
            .arg("scratch_is_private_after_process_exit_and_refuses_unavailable_storage")
            .env(CHILD, vault)
            .env("TMP", path)
            .env("TEMP", path)
            .env("TMPDIR", path)
            .status()
            .unwrap()
            .code()
    };
    assert_eq!(run(&vault, &temp), Some(37));
    assert_eq!(fs::read_dir(&temp).unwrap().count(), 0);
    let blocked = dir.join("blocked");
    fs::write(&blocked, b"occupied").unwrap();
    // A small verification needs no OS scratch file at all.
    assert_eq!(run(&vault, &blocked), Some(37));
    assert_eq!(
        BackupArchive::open(&vault)
            .unwrap()
            .discover(ATTEMPT)
            .unwrap(),
        Some(small.id)
    );
    let vault = dir.join("spill");
    let (source, _) = open_ram(&RamDisk::new(), config(1));
    let mut writer = source.blobs().writer().unwrap();
    for i in 0..48 {
        writer.push(&vec![i; 65536]).unwrap();
    }
    let id = writer.commit().unwrap();
    let mut archive = BackupArchive::create(&vault).unwrap();
    let mut parts = archive.begin(request()).unwrap();
    let top = parts.page(b"root", &[]).unwrap();
    parts.blob(source.blobs().reader(id).unwrap()).unwrap();
    let receipt = parts.finish(cut(), top).unwrap();
    drop(archive);
    assert_eq!(run(&vault, &temp), Some(37));
    assert_eq!(fs::read_dir(&temp).unwrap().count(), 0);
    #[cfg(target_os = "macos")]
    {
        // Exercise tempfile's unlink fallback on a create-only directory.
        let deny = dir.join("deny-delete");
        fs::create_dir(&deny).unwrap();
        let chmod = |flag: &str| {
            process::Command::new("/bin/chmod")
                .args([flag, "everyone deny delete_child"])
                .arg(&deny)
                .status()
                .unwrap()
                .success()
        };
        assert!(chmod("+a"));
        let status = run(&vault, &deny);
        assert!(chmod("-a"));
        assert_eq!(status, Some(38));
        for entry in fs::read_dir(&deny).unwrap() {
            assert_eq!(entry.unwrap().metadata().unwrap().len(), 0);
        }
    }
    assert_eq!(run(&vault, &blocked), Some(38));
    assert_eq!(fs::read(blocked).unwrap(), b"occupied");
    let archive = BackupArchive::open(vault).unwrap();
    assert_eq!(
        archive
            .verify_base(receipt.id, request().limits)
            .unwrap()
            .base()
            .receipt()
            .cut,
        cut()
    );
}
