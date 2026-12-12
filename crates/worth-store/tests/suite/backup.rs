mod archive;
use crate::{config, home, open_ram};
use std::sync::Arc;
use worth_id::CommitId;
use worth_store::{
    BackupArchive, BackupCut, BackupId, BackupReceipt, BackupRequest, DirectoryMode, Error,
    FaultEffect, FaultPlan, Media, MediaOp, RamDisk, RamMedia, RecoveryLimits,
};

const ATTEMPT: [u8; 32] = [7; 32];

#[test]
fn archive_refuses_live_media_and_incomplete_attempt_names() {
    let dir = crate::scratch_dir("backup-live-media");
    let (live, _) =
        worth_store::Store::open(worth_store::FsMedia::open(&dir).unwrap(), config(3)).unwrap();
    assert!(BackupArchive::create(&dir).is_err());
    assert!(BackupArchive::open(&dir).is_err());
    drop(live);
    assert!(BackupArchive::open(&dir).is_err());

    let dir = crate::scratch_dir("backup-abandoned");
    let mut archive = BackupArchive::create(&dir).unwrap();
    archive
        .begin(request())
        .unwrap()
        .page(b"abandoned", &[])
        .unwrap();
    drop(archive);
    let mut archive = BackupArchive::open(&dir).unwrap();
    assert_eq!(archive.discover(ATTEMPT).unwrap(), None);
    assert!(matches!(
        archive.begin(request()),
        Err(Error::DirectoryOccupied)
    ));
}

#[cfg(unix)]
#[test]
fn archive_refuses_linked_ancestors_and_linked_files() {
    use std::os::unix::fs::symlink;
    let root = crate::scratch_dir("backup-links").canonicalize().unwrap();
    let dir = root.join("archive");
    drop(BackupArchive::create(&dir).unwrap());
    let alias = root.join("alias");
    symlink(&dir, &alias).unwrap();
    assert!(BackupArchive::open(&alias).is_err());
    assert!(BackupArchive::create(alias.join("nested")).is_err());
    assert!(!dir.join("nested").exists());
    symlink("worth-archive", dir.join("linked")).unwrap();
    assert!(BackupArchive::open(&dir).is_err());
}

fn request() -> BackupRequest {
    BackupRequest {
        attempt: ATTEMPT,
        deployment: [3; 32],
        limits: RecoveryLimits::default(),
    }
}

fn cut() -> BackupCut {
    BackupCut {
        home: home(1),
        lineage: [2; 32],
        release: [3; 32],
        declarations: [4; 32],
        generation: 5,
        through: 6,
        epoch: 7,
        incarnation: 8,
        authority_floor: -10,
        main: CommitId::from_bytes([11; 32]),
    }
}

fn publish(archive: &mut BackupArchive) -> Result<BackupReceipt, Error> {
    let mut parts = archive.begin(request())?;
    let first = parts.page(b"a", &[])?;
    let second = parts.page(b"b", &[])?;
    let top = parts.page(b"root", &[first, second])?;
    parts.finish(cut(), top)
}

fn uncertain(disk: &RamDisk, mode: DirectoryMode) -> BackupArchive {
    let plan = FaultPlan::crash_at(
        MediaOp::AtomicReplace,
        1,
        FaultEffect::VisibleReplaceSyncFailure,
    );
    BackupArchive::on_media(Arc::new(RamMedia::with_faults(disk, plan)), mode).unwrap()
}

fn reopen(disk: &RamDisk) -> BackupArchive {
    BackupArchive::on_media(Arc::new(RamMedia::new(disk)), DirectoryMode::ExistingOnly).unwrap()
}

fn observe(archive: &BackupArchive, id: BackupId, op: &str) -> String {
    let visible = archive.discover(ATTEMPT).unwrap().is_some();
    let verified = archive.verify(id, RecoveryLimits::default()).is_ok();
    format!(r#"    {{ "op": "{op}", "visible": {visible}, "verified": {verified} }}"#)
}

#[test]
fn only_a_successful_confirmation_makes_the_visible_replacement_durable() {
    let limits = RecoveryLimits::default();
    let mut states = Vec::new();
    for confirmations in 0..=2 {
        let disk = RamDisk::new();
        let mut archive = uncertain(&disk, DirectoryMode::CreateOnly);
        let Err(Error::BackupIndeterminate { id }) = publish(&mut archive) else {
            panic!("replacement must be uncertain")
        };
        assert_eq!(archive.discover(ATTEMPT).unwrap(), Some(id));
        assert_eq!(archive.verify(id, limits).unwrap().receipt().cut, cut());
        states.push(observe(&archive, id, "uncertain"));
        drop(archive);
        if confirmations >= 1 {
            let mut archive = uncertain(&disk, DirectoryMode::ExistingOnly);
            let mut wrong = id.to_bytes();
            wrong[63] ^= 1;
            assert!(archive
                .confirm_completion(BackupId::from_bytes(wrong), limits)
                .is_err());
            assert!(matches!(
                archive.confirm_completion(id, limits),
                Err(Error::BackupIndeterminate { id: same }) if same == id
            ));
            assert_eq!(archive.discover(ATTEMPT).unwrap(), Some(id));
            states.push(observe(&archive, id, "retry"));
        }
        if confirmations == 2 {
            let mut archive = reopen(&disk);
            assert_eq!(archive.confirm_completion(id, limits).unwrap().id, id);
            states.push(observe(&archive, id, "confirm"));
        }
        disk.crash();
        let mut archive = reopen(&disk);
        assert_eq!(
            archive.discover(ATTEMPT).unwrap(),
            (confirmations == 2).then_some(id)
        );
        assert_eq!(archive.verify(id, limits).is_ok(), confirmations == 2);
        states.push(observe(&archive, id, "crash"));
        if confirmations < 2 {
            assert!(matches!(
                archive.confirm_completion(id, limits),
                Err(Error::Corrupt {
                    reason: "missing or wrong-sized archive object",
                    ..
                })
            ));
            states.push(observe(&archive, id, "refused"));
        }
        assert!(matches!(
            archive.begin(request()),
            Err(Error::DirectoryOccupied)
        ));
    }
    let trace = format!(
        "{{\n  \"vars\": [\"s\"],\n  \"states\": [\n    {{}},\n{}\n  ]\n}}\n",
        states.join(",\n")
    );
    super::quint_traces::same_as_committed(
        "backup.itf.json",
        include_str!("../../../../proofs/quint/store/backup.itf.json"),
        &trace,
    );
}

#[test]
fn external_identity_binds_generation_links_and_last_byte() {
    let disk = RamDisk::new();
    let media = Arc::new(RamMedia::new(&disk));
    let mut archive = BackupArchive::on_media(media.clone(), DirectoryMode::CreateOnly).unwrap();
    let receipt = publish(&mut archive).unwrap();
    let limits = RecoveryLimits::default();
    let names = media.list("").unwrap();
    let base = names.iter().find(|name| name.ends_with("-base")).unwrap();
    let root = names
        .iter()
        .find(|name| media.stat(name).unwrap() == Some(80))
        .unwrap();
    media.write_at(base, 124, &4u64.to_le_bytes()).unwrap();
    assert_ne!(archive.discover(ATTEMPT).unwrap(), Some(receipt.id));
    assert!(archive.confirm_completion(receipt.id, limits).is_err());
    media.write_at(base, 124, &5u64.to_le_bytes()).unwrap();
    let links = media.read_range(root, 16, 64).unwrap();
    media.write_at(root, 16, &links[32..]).unwrap();
    media.write_at(root, 48, &links[..32]).unwrap();
    assert!(archive.verify(receipt.id, limits).is_err());
    media.write_at(root, 16, &links).unwrap();
    let readback = archive.verify(receipt.id, limits).unwrap().receipt();
    assert_eq!(
        (readback.id, readback.cut, readback.parts, readback.bytes),
        (receipt.id, receipt.cut, receipt.parts, receipt.bytes)
    );
    assert_ne!(
        readback, receipt,
        "verification cannot authorize activation"
    );
    media.truncate(root, 79).unwrap();
    assert!(archive.verify(receipt.id, limits).is_err());
}

#[test]
fn verified_blob_chunks_are_deduplicated_and_charge_exact_limits() {
    let (source, _) = open_ram(&RamDisk::new(), config(1));
    let mut archive = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let mut parts = archive.begin(request()).unwrap();
    let top = parts.page(b"root", &[]).unwrap();
    for length in [0, 65536, 65537] {
        let id = source.blobs().put(&vec![1; length]).unwrap();
        parts.blob(source.blobs().reader(id).unwrap()).unwrap();
    }
    let receipt = parts.finish(cut(), top).unwrap();
    assert_eq!(receipt.parts, 6);
    let exact = RecoveryLimits {
        max_parts: 6,
        max_bytes: receipt.bytes,
        max_logical_bytes: 131073,
        max_depth: 1,
        max_entries: 0,
    };
    assert_eq!(archive.verify(receipt.id, exact).unwrap().blobs().len(), 3);
    for limits in [
        RecoveryLimits {
            max_parts: 5,
            ..exact
        },
        RecoveryLimits {
            max_bytes: receipt.bytes - 1,
            ..exact
        },
        RecoveryLimits {
            max_logical_bytes: 131072,
            ..exact
        },
        RecoveryLimits {
            max_depth: 0,
            ..exact
        },
    ] {
        assert!(archive.verify(receipt.id, limits).is_err());
    }
}

#[test]
fn chunk_syncs_are_batched_and_verified_content_survives_archive_damage() {
    let (source, _) = open_ram(&RamDisk::new(), config(1));
    let media = Arc::new(RamMedia::new(&RamDisk::new()));
    let mut archive = BackupArchive::on_media(media.clone(), DirectoryMode::CreateOnly).unwrap();
    let counters = media.observer();
    let start = counters.snapshot();
    let mut bytes = Vec::new();
    for i in 0..9 {
        bytes.extend(vec![i; 65536]);
    }
    bytes.extend_from_slice(b"tail");
    let id = source.blobs().put(&bytes).unwrap();
    let mut parts = archive.begin(request()).unwrap();
    let top = parts.page(b"root", &[]).unwrap();
    parts.blob(source.blobs().reader(id).unwrap()).unwrap();
    let receipt = parts.finish(cut(), top).unwrap();
    assert!(counters.snapshot().since(&start).full_syncs < 10);
    let limits = RecoveryLimits::default();
    let verified = archive.verify_base(receipt.id, limits).unwrap();
    let chunks = media
        .list("")
        .unwrap()
        .into_iter()
        .find(|name| name.ends_with("-chunks"))
        .unwrap();
    let end = bytes.len() as u64;
    assert_eq!(media.stat(&chunks).unwrap(), Some(end));
    let last = media.read_range(&chunks, end - 1, 1).unwrap()[0];
    media.write_at(&chunks, end - 1, &[last ^ 1]).unwrap();
    assert!(archive.verify_base(receipt.id, limits).is_err());
    media.write_at(&chunks, end - 1, &[last, 0]).unwrap();
    assert!(archive.confirm_completion(receipt.id, limits).is_err());
    assert_eq!(verified.blobs().read_all(id).unwrap(), bytes);
}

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
    let receipt = publish(&mut BackupArchive::create(&vault).unwrap()).unwrap();
    let run = |path: &std::path::Path| {
        process::Command::new(env::current_exe().unwrap())
            .arg("scratch_is_private_after_process_exit_and_refuses_unavailable_storage")
            .env(CHILD, &vault)
            .env("TMP", path)
            .env("TEMP", path)
            .env("TMPDIR", path)
            .status()
            .unwrap()
            .code()
    };
    assert_eq!(run(&temp), Some(37));
    assert_eq!(fs::read_dir(&temp).unwrap().count(), 0);
    let blocked = dir.join("blocked");
    fs::write(&blocked, b"occupied").unwrap();
    assert_eq!(run(&blocked), Some(38));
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

#[test]
fn packed_files_from_equal_sized_backups_are_not_interchangeable() {
    let (source, _) = open_ram(&RamDisk::new(), config(1));
    let media = Arc::new(RamMedia::new(&RamDisk::new()));
    let mut archive = BackupArchive::on_media(media.clone(), DirectoryMode::CreateOnly).unwrap();
    let [first, second] = [1, 2].map(|byte| {
        let mut parts = archive
            .begin(BackupRequest {
                attempt: [byte; 32],
                ..request()
            })
            .unwrap();
        let top = parts.page(b"root", &[]).unwrap();
        let id = source.blobs().put(&[byte; 17]).unwrap();
        parts.blob(source.blobs().reader(id).unwrap()).unwrap();
        parts.finish(cut(), top).unwrap().id
    });
    let names: Vec<_> = media
        .list("")
        .unwrap()
        .into_iter()
        .filter(|n| n.ends_with("-chunks"))
        .collect();
    let [a, b] = &names[..] else {
        panic!("one pack per backup")
    };
    let left = media.read_range(a, 0, 17).unwrap();
    let right = media.read_range(b, 0, 17).unwrap();
    media.write_at(a, 0, &right).unwrap();
    media.write_at(b, 0, &left).unwrap();
    let verify = |id| archive.verify_base(id, request().limits);
    for id in [first, second] {
        assert!(verify(id).is_err());
    }
    media.write_at(a, 0, &left).unwrap();
    media.write_at(b, 0, &right).unwrap();
    assert!(verify(first).is_ok());
    assert!(verify(second).is_ok());
    media.truncate(a, 16).unwrap();
    assert!(verify(first).is_err());
    media.remove(b).unwrap();
    assert!(verify(second).is_err());
}
