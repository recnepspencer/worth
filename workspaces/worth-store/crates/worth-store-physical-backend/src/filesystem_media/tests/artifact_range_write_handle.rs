//! The range write handle slot: warm range writes into one existing artifact
//! open it once; a mutation of a related path, a mutation without paths, a
//! denied range write, lost ownership and close drop it before their effect,
//! so removals of the written file succeed on every platform. A range write
//! closes a related append handle and keeps an unrelated one.
use super::super::*;
use crate::filesystem_media::artifact_tree::ArtifactHandleCaches;
use worth_proof::TransitionOutcome;
use worth_store_physical_format::{RecordArtifactFile, RecordFrameCoordinate};

const ARENA: RecordArtifactFile = RecordArtifactFile::ExtentArena { arena: 1 };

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

/// An extent arena holding its 8-byte first frame.
fn arena(media: &QualifiedFilesystemMedia) -> ArtifactTreeFile {
    let tree = media.artifact_tree();
    let records = ArtifactTreeDirectory::families().child("records").unwrap();
    tree.create_directory(&records).unwrap();
    let arenas = records.child("arenas").unwrap();
    tree.create_directory(&arenas).unwrap();
    let file = arenas.file(ARENA.file_name()).unwrap();
    assert!(matches!(
        tree.write_new_exact(&file, ArtifactNewWriteRange::at(0, 8).unwrap(), b"original"),
        ArtifactNewWriteOutcome::Completed(_)
    ));
    file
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
        .and_then(ArtifactHandleCaches::cached_range_key)
}

fn write(media: &QualifiedFilesystemMedia, file: &ArtifactTreeFile, at: u64) -> bool {
    let coordinate = RecordFrameCoordinate::new(ARENA, at, 4).unwrap();
    matches!(
        media.artifact_tree().write_arena_range_exact_at(
            file,
            coordinate,
            b"next",
            ArtifactRangeWriteDurabilityRequirement::BufferedWrite,
        ),
        ArtifactRangeWriteOutcome::Completed(_)
    )
}

fn arena_bytes(root: &std::path::Path) -> Vec<u8> {
    std::fs::read(root.join("families/records/arenas").join(ARENA.file_name())).unwrap()
}

#[test]
fn warm_range_writes_into_one_arena_open_it_once() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("warm");
    let media = qualified(&root, MediaFaultSchedule::default());
    let file = arena(&media);
    let before = opens(&media);
    assert!(write(&media, &file, 8));
    assert!(
        opens(&media) - before >= 2,
        "the directory and the file open"
    );
    let warm = opens(&media);
    for index in 0..20 {
        assert!(write(&media, &file, 4 * (19 - index)));
    }
    assert_eq!(opens(&media), warm, "warm range writes reopen nothing");
    assert_eq!(cached(&media), Some(file.coordination_key()));
    assert_eq!(arena_bytes(&root), b"next".repeat(20));
    media.close();
    std::fs::remove_dir_all(&root).expect("close released the arena");
}

#[test]
fn removal_closes_the_range_handle_before_its_effect() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("removed");
    let media = qualified(&root, MediaFaultSchedule::default());
    let file = arena(&media);
    let tree = media.artifact_tree();
    let before = opens(&media);
    assert!(write(&media, &file, 8));
    let cold = opens(&media) - before;
    tree.remove_file_durably(&file).unwrap();
    assert_eq!(cached(&media), None, "removal closes the handle first");
    assert!(!root
        .join("families/records/arenas")
        .join(ARENA.file_name())
        .exists());
    assert!(matches!(
        tree.write_new_exact(&file, ArtifactNewWriteRange::at(0, 4).unwrap(), b"head"),
        ArtifactNewWriteOutcome::Completed(_)
    ));
    let before = opens(&media);
    assert!(write(&media, &file, 4), "the new file, not the removed one");
    assert_eq!(
        opens(&media) - before,
        cold,
        "the directory and file reopen"
    );
    assert_eq!(arena_bytes(&root), b"headnext");
}

#[test]
fn a_denied_range_write_closes_the_handle() {
    let parent = tempfile::tempdir().unwrap();
    let media = qualified(&parent.path().join("denied"), MediaFaultSchedule::default());
    let file = arena(&media);
    assert!(write(&media, &file, 8));
    let past_end = RecordFrameCoordinate::new(ARENA, 12, 4).unwrap();
    assert!(matches!(
        media
            .artifact_tree()
            .write_exact_at(&file, past_end, b"late"),
        ArtifactRangeWriteOutcome::DeniedBeforeEffect(_)
    ));
    assert_eq!(cached(&media), None, "a denied write keeps nothing open");
}

#[test]
fn lost_ownership_closes_the_range_handle() {
    let parent = tempfile::tempdir().unwrap();
    let media = qualified(&parent.path().join("lost"), MediaFaultSchedule::default());
    let file = arena(&media);
    assert!(write(&media, &file, 8));
    media
        .artifact_tree_owner()
        .unwrap()
        .invalidate_mutation_authority();
    assert_eq!(cached(&media), None);
    assert!(!write(&media, &file, 12), "no authority, no write");
    assert_eq!(cached(&media), None);
}

#[test]
fn a_range_write_closes_a_related_append_handle_and_keeps_an_unrelated_one() {
    let parent = tempfile::tempdir().unwrap();
    let media = qualified(
        &parent.path().join("coupled"),
        MediaFaultSchedule::default(),
    );
    let file = arena(&media);
    let tree = media.artifact_tree();
    let wal = ArtifactTreeDirectory::families().child("wal").unwrap();
    tree.create_directory(&wal).unwrap();
    let segment = wal.file("00000001.wal").unwrap();
    tree.write_new(&segment, b"head").unwrap();
    let appended = |target: &ArtifactTreeFile, at| {
        let range = ArtifactAppendRange::new(at, 4).unwrap();
        matches!(
            tree.append_artifact_exact_at(target, range, b"tail"),
            ArtifactAppendOutcome::Completed(_)
        )
    };
    let owner = media.artifact_tree_owner().unwrap();
    let cache = owner.artifact_handles().unwrap();
    assert!(appended(&segment, 4));
    assert!(write(&media, &file, 8));
    assert_eq!(
        cache.cached_append_key(),
        Some(segment.coordination_key()),
        "an unrelated append handle stays open"
    );
    assert_eq!(cached(&media), Some(file.coordination_key()));
    assert!(appended(&file, 12), "an append keeps the range handle");
    assert_eq!(cache.cached_append_key(), Some(file.coordination_key()));
    assert_eq!(cached(&media), Some(file.coordination_key()));
    assert!(write(&media, &file, 0));
    assert_eq!(cache.cached_append_key(), None, "the related one closes");
    assert!(matches!(
        tree.synchronize_directory_effect(&wal),
        ArtifactTreePublicationEffectOutcome::Completed(_)
    ));
    assert_eq!(cached(&media), Some(file.coordination_key()), "unrelated");
    let arenas = ArtifactTreeDirectory::families()
        .child("records")
        .and_then(|records| records.child("arenas"))
        .unwrap();
    assert!(matches!(
        tree.synchronize_directory_effect(&arenas),
        ArtifactTreePublicationEffectOutcome::Completed(_)
    ));
    assert_eq!(
        cached(&media),
        None,
        "the arena's directory closes it first"
    );
}

#[test]
fn a_fault_schedule_opens_every_range_write_exactly_as_uncached() {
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
    let file = arena(&media);
    let before = opens(&media);
    assert!(write(&media, &file, 8));
    let cold = opens(&media) - before;
    assert!(write(&media, &file, 12));
    assert_eq!(opens(&media) - before, 2 * cold, "each write opens");
    assert_eq!(cached(&media), None);
}
