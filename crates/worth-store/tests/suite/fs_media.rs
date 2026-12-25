//! FsMedia: one confined directory of a real file system.

use worth_store::{
    AchievedDurability, DirectoryMode, Durability, Error, FsMedia, Media, Store, StoreSource,
    SyncStrength,
};

use crate::{config, scratch_dir};

mod snapshots;
#[cfg(windows)]
mod windows_namespace;

#[test]
fn a_second_fs_writer_is_refused_until_the_first_lets_go() {
    let dir = scratch_dir("lock");
    let first = FsMedia::open(&dir).unwrap();
    let lease = first.lock().unwrap();
    assert!(matches!(first.lock(), Err(Error::WriterLocked)));
    let second = FsMedia::open(&dir).unwrap();
    assert!(matches!(second.lock(), Err(Error::WriterLocked)));
    #[cfg(windows)]
    assert!(std::fs::remove_file(dir.join("lock")).is_err());
    drop(lease);
    drop(first);
    let _lease = second.lock().unwrap();
}

#[cfg(windows)]
#[test]
fn win32_aliases_are_refused_before_any_directory_or_artifact_is_created() {
    let media = FsMedia::open(scratch_dir("aliases")).unwrap();
    for alias in ["lock.", "a./b", "aux.dat", "a/com1", "lpt9/x", "nul"] {
        assert!(matches!(
            media.atomic_replace(alias, b"x"),
            Err(Error::InvalidName { .. })
        ));
        assert!(matches!(media.list(alias), Err(Error::InvalidName { .. })));
    }
    assert!(media.list("").unwrap().is_empty());
}

#[cfg(windows)]
#[test]
fn a_verbatim_root_that_win32_would_normalize_is_unsupported() {
    let base = scratch_dir("verbatim").canonicalize().unwrap();
    let root = base.join("ambiguous.");
    std::fs::create_dir(&root).unwrap();
    assert!(matches!(
        FsMedia::open(&root),
        Err(Error::Media {
            op: worth_store::MediaOp::SyncNamespace,
            kind: std::io::ErrorKind::Unsupported,
            ..
        })
    ));
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn fs_names_stay_inside_the_root_even_through_symlinks() {
    let dir = scratch_dir("confined");
    let outside = scratch_dir("confined-outside");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, dir.join("escape")).unwrap();
    #[cfg(windows)]
    junction::create(&outside, dir.join("escape")).unwrap();
    let media = FsMedia::open(&dir).unwrap();
    assert!(matches!(
        media.append("../up", b"x"),
        Err(Error::InvalidName { .. })
    ));
    assert!(
        matches!(media.append("lock", b"x"), Err(Error::InvalidName { .. })),
        "the lock file is reserved"
    );
    assert!(media.append("escape/file", b"x").is_err());
    assert_eq!(
        std::fs::read_dir(&outside).unwrap().count(),
        0,
        "nothing was written outside the root"
    );
    let sentinel = outside.join("sentinel");
    std::fs::write(&sentinel, b"safe").unwrap();
    assert!(media.read_range("escape/sentinel", 0, 4).is_err());
    assert!(media.list("escape").is_err());
    assert!(media.atomic_replace("escape/sentinel", b"bad").is_err());
    let _ = media.remove("escape/sentinel");
    assert_eq!(std::fs::read(sentinel).unwrap(), b"safe");
}

#[cfg(windows)]
#[test]
fn windows_sync_requires_write_access_and_counts_only_successful_flushes() {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ};
    use worth_store::MediaOp;

    let dir = scratch_dir("flush-access");
    let media = FsMedia::open(&dir).unwrap();
    media.write_at("data/file", 4, b"x").unwrap();
    let block_write = |name| {
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(dir.join(name))
            .unwrap()
    };
    let before = media.observer().snapshot();
    let file = block_write("data/file");
    assert!(matches!(
        media.sync("data/file", SyncStrength::Full),
        Err(Error::Media {
            op: MediaOp::Sync,
            ..
        })
    ));
    // This handle also denies delete sharing. A refused rename must keep
    // the old bytes and clean up its staging name.
    assert!(matches!(
        media.atomic_replace("data/file", b"replacement"),
        Err(Error::Media {
            op: MediaOp::AtomicReplace,
            ..
        })
    ));
    assert_eq!(media.list("data").unwrap(), ["file"]);
    drop(file);
    let directory = block_write("data");
    assert!(matches!(
        media.sync_namespace("data"),
        Err(Error::Media {
            op: MediaOp::SyncNamespace,
            ..
        })
    ));
    drop(directory);
    assert_eq!(media.observer().snapshot(), before);
    assert_eq!(
        media.sync("data/file", SyncStrength::Full).unwrap(),
        AchievedDurability::PowerLoss
    );
    media.sync_namespace("data").unwrap();
    assert_eq!(media.observer().snapshot().since(&before).syncs(), 2);
    assert_eq!(media.read_range("data/file", 0, 5).unwrap(), b"\0\0\0\0x");
}

#[test]
fn removing_an_artifact_a_reader_has_open_frees_its_name_at_once() {
    let dir = scratch_dir("open-artifact");
    let media = FsMedia::open(&dir).unwrap();
    let mut readers = Vec::new();
    for round in 0..3 {
        media.atomic_replace("old", &[round]).unwrap();
        readers.push(std::fs::File::open(dir.join("old")).unwrap());
        media.remove("old").unwrap();
        assert_eq!(media.stat("old").unwrap(), None);
    }
    assert_eq!(media.observer().snapshot().removals, 3);
    for (round, mut reader) in (0..).zip(readers) {
        let mut kept = Vec::new();
        std::io::Read::read_to_end(&mut reader, &mut kept).unwrap();
        assert_eq!(kept, [round]);
    }
    media.write_at("old", 0, b"new").unwrap();
    media.remove("old").unwrap();
    assert!(media.list("").unwrap().is_empty());
}

#[test]
fn fs_media_appends_writes_truncates_and_removes_durably() {
    let media = FsMedia::open(scratch_dir("operations")).unwrap();
    let _lease = media.lock().unwrap();
    assert_eq!(media.append("a/b/log", b"hello").unwrap(), 0);
    assert_eq!(media.append("a/b/log", b" world").unwrap(), 5);
    media.write_at("a/b/log", 0, b"J").unwrap();
    assert_eq!(
        media.sync("a/b/log", SyncStrength::Full).unwrap(),
        AchievedDurability::PowerLoss
    );
    assert_eq!(media.read_range("a/b/log", 0, 11).unwrap(), b"Jello world");
    assert!(
        matches!(
            media.read_range("a/b/log", 8, 10),
            Err(Error::Corrupt { .. })
        ),
        "a short read is refused"
    );
    media.truncate("a/b/log", 5).unwrap();
    assert_eq!(
        media.append("a/b/log", b"!").unwrap(),
        5,
        "appends continue at the truncated length"
    );
    assert_eq!(media.stat("a/b/log").unwrap(), Some(6));
    media.remove("a/b/log").unwrap();
    media.remove("a/b/log").unwrap();
    assert_eq!(media.stat("a/b/log").unwrap(), None);
    assert_eq!(
        media.list("").unwrap(),
        ["a"],
        "the lock file is not listed"
    );
}

#[test]
fn fs_namespace_sync_flushes_real_directories_and_refuses_files() {
    let media = FsMedia::open(scratch_dir("namespace-sync")).unwrap();
    let _lease = media.lock().unwrap();
    media.write_at("a/b/log", 0, b"x").unwrap();
    let before = media.observer().snapshot();
    media.sync_namespace("").unwrap();
    media.sync_namespace("a/b").unwrap();
    assert_eq!(
        media.observer().snapshot().since(&before).namespace_syncs,
        2,
        "the root and a nested directory are each flushed"
    );
    assert!(
        matches!(media.sync_namespace("a/b/log"), Err(Error::Media { .. })),
        "a file is not flushed as a directory"
    );
}

#[test]
fn fs_atomic_replace_publishes_without_leaving_temporaries() {
    let media = FsMedia::open(scratch_dir("replace")).unwrap();
    media.append("dir/name", b"stale").unwrap();
    media.atomic_replace("dir/name", b"one").unwrap();
    media.atomic_replace("dir/name", b"two").unwrap();
    assert_eq!(media.list("dir").unwrap(), ["name"]);
    assert_eq!(media.read_range("dir/name", 0, 3).unwrap(), b"two");
    assert_eq!(
        media.append("dir/name", b"+").unwrap(),
        3,
        "appends see the replaced file"
    );
}

#[test]
fn fs_barrier_sync_reports_what_the_platform_promises() {
    let media = FsMedia::open(scratch_dir("barrier")).unwrap();
    media.append("f", b"x").unwrap();
    let achieved = media.sync("f", SyncStrength::Barrier).unwrap();
    let expected = if cfg!(target_vendor = "apple") {
        AchievedDurability::Ordered
    } else {
        AchievedDurability::PowerLoss
    };
    assert_eq!(achieved, expected);
}

#[test]
fn appends_to_more_files_than_the_handle_cache_holds_stay_ordered() {
    let media = FsMedia::open(scratch_dir("handles")).unwrap();
    for round in 0..3_u8 {
        for file in 0..40 {
            media.append(&format!("f/{file:02}"), &[round]).unwrap();
        }
    }
    for file in 0..40 {
        assert_eq!(
            media.read_range(&format!("f/{file:02}"), 0, 3).unwrap(),
            [0, 1, 2]
        );
    }
}

#[test]
fn a_store_on_fs_media_recovers_its_records_after_reopen() {
    let dir = scratch_dir("store");
    let (store, _) = Store::open(FsMedia::open(&dir).unwrap(), config(3)).unwrap();
    let proof = store
        .commit(b"on disk", Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    assert!(matches!(
        Store::open(FsMedia::open(&dir).unwrap(), config(3)),
        Err(Error::WriterLocked)
    ));
    drop(store);
    let (_, recovery) = Store::open(FsMedia::open(&dir).unwrap(), config(3)).unwrap();
    assert_eq!(recovery.records()[0].payload(), b"on disk");
    assert_eq!(recovery.records()[0].stamp(), proof.stamp());
}

/// Eight threads upload the same three-chunk blob at once, so every chunk
/// and the object record are replaced concurrently under one name: each
/// replace stages its own file, so every upload commits the same blob.
#[test]
fn concurrent_identical_uploads_on_fs_media_all_commit_the_blob() {
    let media = FsMedia::open(scratch_dir("identical-uploads")).unwrap();
    let (store, _) = Store::open(media, config(1)).unwrap();
    let bytes = crate::Seed::new(11).bytes(3 << 16);
    for _ in 0..4 {
        let blobs: Vec<_> = std::thread::scope(|scope| {
            let uploads: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| store.blobs().put(&bytes)))
                .collect();
            uploads
                .into_iter()
                .map(|upload| upload.join().unwrap())
                .collect()
        });
        let first = *blobs[0].as_ref().unwrap();
        for blob in &blobs {
            assert_eq!(blob.as_ref().ok(), Some(&first), "{blob:?}");
        }
        assert_eq!(store.blobs().read_all(first).unwrap(), bytes);
    }
}

/// A staging file a crashed process left behind is replaced, not refused.
#[test]
fn a_staging_file_left_by_a_crash_does_not_block_atomic_replace() {
    let dir = scratch_dir("leftover-staging");
    std::fs::write(dir.join("manifest.0.tmp"), b"left by a crash").unwrap();
    let media = FsMedia::open(&dir).unwrap();
    media.atomic_replace("manifest", b"new").unwrap();
    assert_eq!(std::fs::read(dir.join("manifest")).unwrap(), b"new");
    assert!(!dir.join("manifest.0.tmp").exists());
}

/// A crash before the first application commit can leave a valid
/// manifest and WAL header but no home. No recovery repair is authorized.
#[test]
fn an_epoch_reservation_alone_is_not_an_existing_home() {
    let dir = scratch_dir("no-home-records");
    let source = |mode| StoreSource::Directory(dir.clone(), mode);
    let (store, recovery) = Store::open_from(source(DirectoryMode::CreateOnly), config(1)).unwrap();
    assert!(recovery.records().is_empty());
    drop(store);
    let media = FsMedia::open(&dir).unwrap();
    let name = format!("wal/{}", media.list("wal").unwrap()[0]);
    let end = media.append(&name, b"torn").unwrap();
    let manifest = std::fs::read(dir.join("manifest")).unwrap();
    assert!(matches!(
        Store::open_from(source(DirectoryMode::ExistingOnly), config(1)),
        Err(Error::NotFound { .. })
    ));
    assert_eq!(manifest, std::fs::read(dir.join("manifest")).unwrap());
    assert_eq!(media.read_range(&name, end, 4).unwrap(), b"torn");
}

/// Replayable schedules for DirectoryOpen.qnt. The first successful
/// creator writes a record. All later admissions must recover that record.
#[test]
fn seeded_directory_opens_obey_occupancy_and_writer_ownership() {
    use DirectoryMode::{CreateOnly, ExistingOnly};
    let root = scratch_dir("directory-schedules");
    for seed in 0..64 {
        let mut rng = crate::Seed::new(seed);
        let dir = root.join(seed.to_string());
        let mut held = None;
        let mut initialized = false;
        let mut opens = 0;
        for step in 0..8 {
            let (mode, identity) = match rng.below(4) {
                0 => (CreateOnly, 1),
                1 => (ExistingOnly, 1),
                2 => (ExistingOnly, 2),
                _ => {
                    drop(held.take());
                    continue;
                }
            };
            let allowed = held.is_none() && identity == 1 && (mode == ExistingOnly) == initialized;
            let result =
                Store::open_from(StoreSource::Directory(dir.clone(), mode), config(identity));
            assert_eq!(result.is_ok(), allowed, "seed {seed}, step {step}");
            if let Ok((store, recovery)) = result {
                opens += 1;
                assert_eq!(store.epoch().get(), opens, "seed {seed}, step {step}");
                if initialized {
                    assert_eq!(recovery.records()[0].payload(), seed.to_le_bytes());
                } else {
                    store
                        .commit(&seed.to_le_bytes(), Durability::StrictFullSync, ())
                        .unwrap()
                        .durable()
                        .unwrap();
                    initialized = true;
                }
                held = Some(store);
            }
        }
    }
}
