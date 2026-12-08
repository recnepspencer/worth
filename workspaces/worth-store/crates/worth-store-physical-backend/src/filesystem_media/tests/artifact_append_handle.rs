//! The append handle reuse slot: warm sequential appends and synchronizations
//! of one artifact open it once; a mutation of a related path, a mutation
//! without paths, a failed append, lost ownership and close drop it before
//! their effect, so deletes and renames of the appended file succeed on every
//! platform. Mutations of unrelated paths and synchronizations of other
//! artifacts keep it.
use super::super::*;
use crate::filesystem_media::artifact_tree::{keys_related, ArtifactHandleCaches};
use worth_proof::TransitionOutcome;

fn qualified(root: &std::path::Path, schedule: MediaFaultSchedule) -> QualifiedFilesystemMedia {
    let request = FilesystemQualificationRequest::certification(
        root,
        FilesystemAccessPosture::CoordinatedServiceAccount,
    )
    .with_fault_schedule(schedule);
    match FilesystemMediaOwner::qualify(request).into_raw() {
        TransitionOutcome::Success(media) => media,
        _ => panic!("qualification failed"),
    }
}

fn segment(media: &QualifiedFilesystemMedia) -> (ArtifactTreeDirectory, ArtifactTreeFile) {
    let wal = ArtifactTreeDirectory::families().child("wal").unwrap();
    let tree = media.artifact_tree();
    tree.create_directory(&wal).unwrap();
    let segment = wal.file("00000001.wal").unwrap();
    tree.write_new(&segment, b"head").unwrap();
    (wal, segment)
}

/// File and directory opens so far.
fn opens(media: &QualifiedFilesystemMedia) -> u64 {
    let counters = media.counters();
    counters.attempts_for(MediaOperationRole::OpenExisting)
        + counters.attempts_for(MediaOperationRole::OpenDirectory)
}

fn cached(media: &QualifiedFilesystemMedia) -> Option<String> {
    media
        .artifact_tree_owner()
        .unwrap()
        .artifact_handles()
        .and_then(ArtifactHandleCaches::cached_append_key)
}

fn append(media: &QualifiedFilesystemMedia, file: &ArtifactTreeFile, at: u64) -> bool {
    let range = ArtifactAppendRange::new(at, 8).unwrap();
    matches!(
        media
            .artifact_tree()
            .append_artifact_exact_at(file, range, b"framed!!"),
        ArtifactAppendOutcome::Completed(_)
    )
}

/// Appends at the end of the freshly written segment; returns the opens it took.
fn cold_append(media: &QualifiedFilesystemMedia, file: &ArtifactTreeFile) -> u64 {
    let before = opens(media);
    assert!(append(media, file, 4));
    let cold = opens(media) - before;
    assert!(cold >= 2, "the directory and the file open");
    cold
}

fn sync(media: &QualifiedFilesystemMedia, file: &ArtifactTreeFile) {
    assert!(matches!(
        media.artifact_tree().synchronize_file_effect(file),
        ArtifactTreePublicationEffectOutcome::Completed(_)
    ));
}

#[test]
fn warm_sequential_appends_and_syncs_open_the_segment_once() {
    let parent = tempfile::tempdir().unwrap();
    let media = qualified(&parent.path().join("warm"), MediaFaultSchedule::default());
    let (_, segment) = segment(&media);
    assert!(append(&media, &segment, 4));
    let warm = opens(&media);
    for index in 1..=20 {
        assert!(append(&media, &segment, 4 + 8 * index));
        sync(&media, &segment);
    }
    assert_eq!(opens(&media), warm, "warm appends and syncs reopen nothing");
    assert_eq!(cached(&media), Some("families/wal/00000001.wal".to_owned()));
    let path = parent.path().join("warm/families/wal/00000001.wal");
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 4 + 8 * 21);
    media.close();
    std::fs::remove_dir_all(parent.path().join("warm")).expect("close released the segment");
}

#[test]
fn removal_and_replacement_close_the_handle_before_their_effect() {
    let parent = tempfile::tempdir().unwrap();
    let media = qualified(&parent.path().join("names"), MediaFaultSchedule::default());
    let (wal, segment) = segment(&media);
    let tree = media.artifact_tree();
    let cold = cold_append(&media, &segment);

    tree.remove_file_durably(&segment).unwrap();
    assert_eq!(cached(&media), None, "removal closes the handle first");
    assert!(!parent
        .path()
        .join("names/families/wal/00000001.wal")
        .exists());
    tree.write_new(&segment, b"r").unwrap();
    let before = opens(&media);
    assert!(
        append(&media, &segment, 1),
        "the new file, not the removed one"
    );
    assert_eq!(
        opens(&media) - before,
        cold,
        "the directory and file reopen"
    );

    let successor = wal.file("00000002.wal").unwrap();
    tree.write_new(&successor, b"next").unwrap();
    assert_eq!(
        cached(&media).as_deref(),
        Some("families/wal/00000001.wal"),
        "creating another file keeps the handle"
    );
    assert!(append(&media, &segment, 9));
    assert!(matches!(
        tree.replace_effect(&successor, &segment),
        ArtifactTreePublicationEffectOutcome::Completed(_)
    ));
    assert_eq!(cached(&media), None, "replacement closes the handle first");
    assert!(append(&media, &segment, 4), "the replacing file's end");
    let path = parent.path().join("names/families/wal/00000001.wal");
    assert_eq!(std::fs::read(path).unwrap(), b"nextframed!!");
}

#[test]
fn truncation_and_a_denied_append_close_the_handle() {
    let parent = tempfile::tempdir().unwrap();
    let media = qualified(&parent.path().join("trunc"), MediaFaultSchedule::default());
    let (_, segment) = segment(&media);
    let cold = cold_append(&media, &segment);
    assert!(append(&media, &segment, 12));

    media
        .artifact_tree()
        .truncate_file_durably(&segment, 12)
        .unwrap();
    assert_eq!(cached(&media), None, "truncation closes the handle first");
    assert!(
        !append(&media, &segment, 20),
        "the old end is past the new length"
    );
    assert_eq!(cached(&media), None, "a denied append keeps nothing open");
    let before = opens(&media);
    assert!(append(&media, &segment, 12));
    assert_eq!(opens(&media) - before, cold);
    assert!(append(&media, &segment, 20));
    assert_eq!(opens(&media) - before, cold);
}

#[test]
fn lost_ownership_closes_the_handle() {
    let parent = tempfile::tempdir().unwrap();
    let media = qualified(&parent.path().join("lost"), MediaFaultSchedule::default());
    let (_, segment) = segment(&media);
    assert!(append(&media, &segment, 4));
    media
        .artifact_tree_owner()
        .unwrap()
        .invalidate_mutation_authority();
    assert_eq!(cached(&media), None);
    assert!(!append(&media, &segment, 12), "no authority, no append");
    assert_eq!(cached(&media), None);
}

#[test]
fn a_fault_schedule_opens_every_append_exactly_as_uncached() {
    let parent = tempfile::tempdir().unwrap();
    let never = MediaFaultRule::for_certification(
        MediaOperationRole::AtomicReplace,
        u64::MAX,
        MediaFaultDirective::FailBefore {
            kind: std::io::ErrorKind::Other,
            raw_os_error: None,
        },
    );
    let schedule = MediaFaultSchedule::for_certification(vec![never]).unwrap();
    let media = qualified(&parent.path().join("faulted"), schedule);
    let (_, segment) = segment(&media);
    let cold = cold_append(&media, &segment);
    let before = opens(&media);
    assert!(append(&media, &segment, 12));
    sync(&media, &segment);
    assert_eq!(
        opens(&media) - before,
        2 * cold,
        "append and sync each open"
    );
    assert_eq!(cached(&media), None);
}

/// `specs/lean/wal_append_handle/WalAppendHandle.lean` decides this trace:
/// `vectorTrace_opens` (5 file opens inside appends and syncs),
/// `vectorTrace_writes` (8 appends land) and `vectorTrace_slot` (nothing
/// cached after the removal).
#[test]
fn append_handle_reproduces_the_lean_model_vectors() {
    let parent = tempfile::tempdir().unwrap();
    let media = qualified(
        &parent.path().join("vectors"),
        MediaFaultSchedule::default(),
    );
    let (wal, segment) = segment(&media);
    let tree = media.artifact_tree();
    let data_directory = ArtifactTreeDirectory::families().child("data").unwrap();
    tree.create_directory(&data_directory).unwrap();
    let (sibling, data) = (
        wal.file("00000002.wal").unwrap(),
        data_directory.file("00000001.dat").unwrap(),
    );
    let mut landed = 0;
    let mut opened = 0;
    let mut counted = |effect: &dyn Fn() -> bool| {
        let before = media
            .counters()
            .attempts_for(MediaOperationRole::OpenExisting);
        let completed = effect();
        opened += media
            .counters()
            .attempts_for(MediaOperationRole::OpenExisting)
            - before;
        completed
    };
    let synced = |file: &ArtifactTreeFile| {
        sync(&media, file);
        true
    };
    for at in [4, 12] {
        landed += u64::from(counted(&|| append(&media, &segment, at)));
    }
    assert!(counted(&|| synced(&segment)));
    tree.write_new(&sibling, b"next").unwrap();
    landed += u64::from(counted(&|| append(&media, &segment, 20)));
    tree.write_new(&data, b"data").unwrap();
    assert!(counted(&|| synced(&data)));
    landed += u64::from(counted(&|| append(&media, &segment, 28)));
    tree.truncate_file_durably(&segment, 12).unwrap();
    for at in [12, 20, 99, 28] {
        landed += u64::from(counted(&|| append(&media, &segment, at)));
    }
    tree.remove_file_durably(&sibling).unwrap();
    landed += u64::from(counted(&|| append(&media, &segment, 36)));
    assert!(counted(&|| synced(&data)));
    tree.remove_file_durably(&segment).unwrap();
    assert_eq!((opened, landed), (5, 8));
    assert_eq!(cached(&media), None);
}

#[test]
fn keys_related_matches_equal_ancestor_and_aliasable_keys_only() {
    let segment = "families/wal/00000001.wal";
    for related in [
        segment,
        "families/WAL/00000001.WAL",
        "families/wal",
        "families",
        "families/wal/0000~1.wal",
        "families/wäl",
    ] {
        assert!(keys_related(related, segment), "{related}");
        assert!(keys_related(segment, related), "{related}");
    }
    for unrelated in [
        "families/wal/00000002.wal",
        "families/wal2",
        "families/data/00000001.dat",
        "staging/wal/00000001.wal",
    ] {
        assert!(!keys_related(unrelated, segment), "{unrelated}");
    }
}

#[test]
fn a_related_directory_mutation_closes_the_handle_and_an_unrelated_one_keeps_it() {
    let parent = tempfile::tempdir().unwrap();
    let media = qualified(&parent.path().join("scoped"), MediaFaultSchedule::default());
    let (wal, segment) = segment(&media);
    let tree = media.artifact_tree();
    assert!(append(&media, &segment, 4));
    let data = ArtifactTreeDirectory::families().child("data").unwrap();
    tree.create_directory(&data).unwrap();
    assert!(matches!(
        tree.synchronize_directory_effect(&data),
        ArtifactTreePublicationEffectOutcome::Completed(_)
    ));
    assert!(
        cached(&media).is_some(),
        "another directory keeps the handle"
    );
    assert!(matches!(
        tree.synchronize_directory_effect(&wal),
        ArtifactTreePublicationEffectOutcome::Completed(_)
    ));
    assert_eq!(
        cached(&media),
        None,
        "the segment's directory closes it first"
    );
}

#[test]
fn a_related_mutation_voids_an_outstanding_lease() {
    let parent = tempfile::tempdir().unwrap();
    let media = qualified(&parent.path().join("leased"), MediaFaultSchedule::default());
    let (_, segment) = segment(&media);
    assert!(append(&media, &segment, 4));
    let owner = media.artifact_tree_owner().unwrap();
    let cache = owner.artifact_handles().unwrap();
    let key = segment.coordination_key();
    for (path, kept) in [
        ("families/data/00000001.dat", true),
        ("families/wal", false),
    ] {
        let (lease, open) = cache.take_append(&key);
        cache.invalidate_related(&[path.to_owned()]);
        cache.restore_append(lease, open.expect("the segment handle is cached"));
        assert_eq!(cached(&media).is_some(), kept, "{path}");
        if !kept {
            assert!(append(&media, &segment, 12), "the segment reopens");
        }
    }
}

#[test]
fn lost_ownership_seals_in_flight_append_handle_restore() {
    let parent = tempfile::tempdir().unwrap();
    let media = qualified(&parent.path().join("sealed"), MediaFaultSchedule::default());
    let (_, segment) = segment(&media);
    assert!(append(&media, &segment, 4));
    let key = segment.coordination_key();
    let owner = media.artifact_tree_owner().unwrap();
    let cache = owner.artifact_handles().unwrap();
    let (lease, open) = cache.take_append(&key);
    let open = open.expect("warm append cached the segment handle");
    media
        .artifact_tree_owner()
        .unwrap()
        .invalidate_mutation_authority();
    cache.restore_append(lease, open);
    assert_eq!(
        cached(&media),
        None,
        "sealing prevents an in-flight lease from repopulating the cache"
    );
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "category: coordinated storage-owner unit-test harness; exercises concurrent append and removal synchronization across two OS threads"
)]
fn concurrent_append_and_removal_never_leaves_stale_cached_handle() {
    let parent = tempfile::tempdir().unwrap();
    let media = std::sync::Arc::new(qualified(
        &parent.path().join("concurrent"),
        MediaFaultSchedule::default(),
    ));
    let (wal, seg) = segment(&media);
    let _ = wal;
    for round in 0..8_u64 {
        if round > 0 {
            media.artifact_tree().write_new(&seg, b"head").unwrap();
        }
        assert!(append(&media, &seg, 4));
        let start = std::sync::Arc::new(std::sync::Barrier::new(2));
        let append_media = std::sync::Arc::clone(&media);
        let append_seg = seg.clone();
        let append_start = std::sync::Arc::clone(&start);
        let appender = std::thread::spawn(move || {
            append_start.wait();
            let _ = append(&append_media, &append_seg, 12);
            let _ = append_media
                .artifact_tree()
                .synchronize_file_effect(&append_seg);
        });
        start.wait();
        media
            .artifact_tree()
            .remove_file_durably(&seg)
            .unwrap_or_else(|e| panic!("round {round} removal must not hit sharing error: {e:?}"));
        appender.join().unwrap();
        assert_eq!(
            cached(&media),
            None,
            "round {round} removal must not leave a stale cached handle"
        );
    }
}
