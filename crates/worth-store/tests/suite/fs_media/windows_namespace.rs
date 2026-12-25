//! Distinguish missing entries from unsupported Windows namespaces.

use std::fs;
use std::os::windows::fs::{symlink_dir, symlink_file};

use worth_store::{Error, FsMedia, Media, MediaOp, SyncStrength};

use crate::scratch_dir;

// Exercise the production identity check with different path observations
// without changing a machine's drive mappings or mounting a test volume.
#[path = "../../../src/media/fs_media/windows_namespace/dos_path.rs"]
mod dos_path;

#[test]
fn a_dos_path_must_reopen_the_pinned_directory() {
    use cap_std::fs::Dir;
    use windows_namespace_request_sys::{FinalPathFlags, QueryFinalPath};

    let root = scratch_dir("dos-identity").canonicalize().unwrap();
    let pinned = Dir::open_ambient_dir(&root, cap_std::ambient_authority()).unwrap();
    let guid = QueryFinalPath::new(pinned.try_clone().unwrap().into_std_file())
        .with_flags(FinalPathFlags::VOLUME_NAME_GUID)
        .perform()
        .unwrap()
        .to_os_string();
    dos_path::require_dos_path(&pinned).unwrap();
    dos_path::verify_identity(&pinned, root.as_os_str()).unwrap();
    let different = root.join("different");
    fs::create_dir(&different).unwrap();
    for invalid in [
        guid,
        different.into_os_string(),
        root.join("missing").into_os_string(),
    ] {
        assert_eq!(
            dos_path::verify_identity(&pinned, &invalid)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::Unsupported,
            "{invalid:?}"
        );
    }
}

#[test]
fn unsupported_parent_leaves_missing_descendants_absent() {
    use worth_store::{DirectoryMode, Store, StoreSource};

    let base = scratch_dir("unsupported-parent").canonicalize().unwrap();
    let parent = base.join("ambiguous.");
    fs::create_dir(&parent).unwrap();
    for first in [parent.join("missing"), base.join("new.")] {
        let source = StoreSource::Directory(first.join("home"), DirectoryMode::CreateOnly);
        assert!(matches!(
            Store::open_from(source, crate::config(1)),
            Err(Error::Media {
                op: MediaOp::SyncNamespace,
                kind: std::io::ErrorKind::Unsupported,
                ..
            })
        ));
        assert!(!first.try_exists().unwrap());
    }
}

#[test]
fn only_absent_entries_count_as_missing() {
    let dir = scratch_dir("missing-entry");
    let media = FsMedia::open(&dir).unwrap();
    media.atomic_replace("data/file", b"keep").unwrap();
    for missing in ["missing/child", "data/missing"] {
        assert!(media.list(missing).unwrap().is_empty());
        media.remove(missing).unwrap();
        assert_eq!(media.stat(missing).unwrap(), None);
    }
    // An unresolved name introduced after open must not look like an
    // empty journal directory or an already deleted artifact.
    symlink_dir("missing", dir.join("data/link")).unwrap();
    assert!(matches!(
        media.list("data/link"),
        Err(Error::Media {
            op: MediaOp::List,
            ..
        })
    ));
    assert!(matches!(
        media.remove("data/link/file"),
        Err(Error::Media {
            op: MediaOp::Remove,
            ..
        })
    ));
    assert!(matches!(
        media.stat("data/link/file"),
        Err(Error::Media { .. })
    ));
    assert_eq!(media.observer().snapshot().removals, 0);
    assert_eq!(fs::read(dir.join("data/file")).unwrap(), b"keep");
}

#[test]
fn a_relative_link_cannot_select_a_normalized_sibling() {
    let dir = scratch_dir("relative-link").canonicalize().unwrap();
    let media = FsMedia::open(&dir).unwrap();
    for (target, sibling, link) in [("dot.", "dot", "a"), ("space ", "space", "b")] {
        let exact = dir.join(target);
        let other = dir.join(sibling);
        fs::create_dir(&exact).unwrap();
        fs::create_dir(&other).unwrap();
        fs::write(exact.join("file"), b"exact").unwrap();
        fs::write(other.join("file"), b"other").unwrap();
        fs::write(other.join("sentinel"), b"private").unwrap();
        symlink_dir(target, dir.join(link)).unwrap();
        assert_eq!(fs::read_link(dir.join(link)).unwrap().as_os_str(), target);
        let file = format!("{link}/file");
        let before = media.observer().snapshot();
        assert!(matches!(media.list(link), Err(Error::Media { .. })));
        assert!(media.sync_namespace(link).is_err());
        assert!(media.read_range(&file, 0, 5).is_err());
        assert!(media.stat(&file).is_err());
        assert!(media.sync(&file, SyncStrength::Full).is_err());
        assert!(media.write_at(&file, 0, b"bad").is_err());
        assert!(media.append(&file, b"bad").is_err());
        assert!(media.truncate(&file, 0).is_err());
        assert!(media.atomic_replace(&file, b"bad").is_err());
        assert!(media.remove(&file).is_err());
        assert!(media
            .write_at(&format!("{link}/new/file"), 0, b"bad")
            .is_err());
        assert_eq!(media.observer().snapshot(), before);
        assert_eq!(fs::read(exact.join("file")).unwrap(), b"exact");
        assert_eq!(fs::read(other.join("file")).unwrap(), b"other");
        assert_eq!(fs::read_dir(&exact).unwrap().count(), 1);
        assert_eq!(fs::read_dir(&other).unwrap().count(), 2);
    }
}

#[test]
fn an_artifact_link_cannot_redirect_a_write_or_be_replaced_or_unlinked() {
    let dir = scratch_dir("artifact-link");
    let media = FsMedia::open(&dir).unwrap();
    fs::write(dir.join("file"), b"keep").unwrap();
    symlink_file("file", dir.join("link")).unwrap();
    assert!(media.write_at("link", 0, b"bad").is_err());
    assert!(media.atomic_replace("link", b"bad").is_err());
    assert!(media.remove("link").is_err());
    assert_eq!(fs::read_link(dir.join("link")).unwrap().as_os_str(), "file");
    symlink_file("file", dir.join("manifest.0.tmp")).unwrap();
    let reopened = FsMedia::open(&dir).unwrap();
    assert!(reopened.atomic_replace("manifest", b"bad").is_err());
    assert!(dir.join("manifest.0.tmp").is_symlink());
    assert!(!dir.join("manifest").exists());
    assert_eq!(fs::read(dir.join("file")).unwrap(), b"keep");
}

#[test]
fn cached_appends_keep_their_name_until_the_handle_closes() {
    let dir = scratch_dir("append-identity");
    let media = FsMedia::open(&dir).unwrap();
    let log = dir.join("log");
    let moved = dir.join("moved");
    assert_eq!(media.append("log", b"first").unwrap(), 0);
    assert_eq!(
        fs::rename(&log, &moved).unwrap_err().raw_os_error(),
        Some(32)
    );
    assert_eq!(media.append("log", b"next").unwrap(), 5);
    media.sync("log", SyncStrength::Full).unwrap();
    drop(media);
    let reopened = FsMedia::open(&dir).unwrap();
    assert_eq!(reopened.read_range("log", 0, 9).unwrap(), b"firstnext");
    fs::rename(log, moved).unwrap();
}

#[test]
fn a_tombstone_a_crash_left_is_no_artifact_and_goes_with_the_next_removal() {
    let dir = scratch_dir("tombstones");
    let left = "#removed-0000000000000000";
    // Entries that only resemble a tombstone stay, and are listed.
    let others = ["#REMOVED-0000000000000001", "#removed-2", "removed-3"];
    for name in others {
        fs::write(dir.join(name), name).unwrap();
    }
    let folder = dir.join("#removed-0000000000000004");
    fs::create_dir(&folder).unwrap();
    fs::write(dir.join(left), b"left by a crash").unwrap();
    fs::write(dir.join("old"), b"old").unwrap();
    let media = FsMedia::open(&dir).unwrap();
    assert!(matches!(media.stat(left), Err(Error::InvalidName { .. })));
    media.remove("old").unwrap();
    assert!(!dir.join(left).exists());
    assert_eq!(media.list("").unwrap(), others);
    for name in others {
        assert_eq!(fs::read(dir.join(name)).unwrap(), name.as_bytes());
    }
    assert!(folder.is_dir());
}
