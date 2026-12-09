//! FsMedia: one confined directory of a real file system.

use worth_store::{AchievedDurability, Durability, Error, FsMedia, Media, Store, SyncStrength};

use crate::{config, scratch_dir};

#[test]
fn a_second_fs_writer_is_refused_until_the_first_lets_go() {
    let dir = scratch_dir("lock");
    let first = FsMedia::open(&dir).unwrap();
    first.lock().unwrap();
    let second = FsMedia::open(&dir).unwrap();
    assert!(matches!(second.lock(), Err(Error::WriterLocked)));
    drop(first);
    second.lock().unwrap();
}

#[test]
fn fs_names_stay_inside_the_root_even_through_symlinks() {
    let dir = scratch_dir("confined");
    let outside = scratch_dir("confined-outside");
    std::os::unix::fs::symlink(&outside, dir.join("escape")).unwrap();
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
}

#[test]
fn fs_media_appends_writes_truncates_and_removes_durably() {
    let media = FsMedia::open(scratch_dir("operations")).unwrap();
    media.lock().unwrap();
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
    media.lock().unwrap();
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
